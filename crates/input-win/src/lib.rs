pub mod clipfiles;

use eeaao_ble_win::BleHidHandle;
#[cfg(target_os = "windows")]
use eeaao_core::ClipboardContent;
#[cfg(target_os = "windows")]
use eeaao_core::applog;
use eeaao_core::{AppSettings, DeviceOs, DeviceRole};
use eeaao_net::lan::{LanInboundEvent, LanServiceHandle};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub struct InputStateSnapshot {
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

impl Default for InputStateSnapshot {
    fn default() -> Self {
        Self {
            active_device_id: "windows".into(),
            active_device_name: "Windows PC (Hub)".into(),
            active_os: DeviceOs::Windows,
            layout_swapping_active: false,
            controlled_by_peer: None,
            paired_host_id: None,
            paired_host_name: None,
            pairing_seq: 0,
            last_event: "Control is on Windows".into(),
            running: false,
        }
    }
}

pub enum InputCommand {
    SwitchTo(String),
    ReturnLocal(String),
    ToggleNext,
    SendConsumerTap(u8),
    TypeClipboard,
    LanEvent(LanInboundEvent),
    Shutdown,
}

pub struct InputEngineHandle {
    settings: Arc<Mutex<AppSettings>>,
    snapshot: Arc<Mutex<InputStateSnapshot>>,
    cmd_tx: std::sync::mpsc::Sender<InputCommand>,
    stop: Arc<AtomicBool>,
}

impl InputEngineHandle {
    pub fn snapshot(&self) -> InputStateSnapshot {
        self.snapshot.lock().unwrap().clone()
    }

    pub fn switch_to(&self, id: &str) {
        let _ = self.cmd_tx.send(InputCommand::SwitchTo(id.to_string()));
    }

    pub fn return_local(&self, reason: &str) {
        let _ = self.cmd_tx.send(InputCommand::ReturnLocal(reason.to_string()));
    }

    pub fn toggle_next(&self) {
        let _ = self.cmd_tx.send(InputCommand::ToggleNext);
    }

    pub fn send_consumer_tap(&self, bit: u8) {
        let _ = self.cmd_tx.send(InputCommand::SendConsumerTap(bit));
    }

    pub fn type_clipboard(&self) {
        let _ = self.cmd_tx.send(InputCommand::TypeClipboard);
    }

    pub fn handle_lan_event(&self, ev: LanInboundEvent) {
        let _ = self.cmd_tx.send(InputCommand::LanEvent(ev));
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
        let _ = self.cmd_tx.send(InputCommand::Shutdown);
    }
}

#[cfg(target_os = "windows")]
mod win_input {
    use super::*;
    use crate::clipfiles;
    use eeaao_core::{
        hid_usage_to_vk, modifier_mask_from_vk, remap_modifiers, vk_to_consumer_bit,
        vk_to_hid_usage, ConsumerBits, DeviceTransport, EscapeCounter, HidFrame, KeyboardReport,
        LanPacket, MouseReport, ScreenEdge, SustainedEdgeGuard, VirtualScreenCursor,
    };
    use sha2::{Digest, Sha256};
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::OnceLock;
    use std::time::Instant;
    use windows::core::PCWSTR;
    use windows::Win32::Devices::HumanInterfaceDevice::{
        HidP_GetUsages, HidP_Input, PHIDP_PREPARSED_DATA,
    };
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
    };
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        eMultimedia, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::{
        SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT,
        KEYEVENTF_EXTENDEDKEY,
        KEYEVENTF_KEYUP, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
        MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
        MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEINPUT, VIRTUAL_KEY, VK_LCONTROL, VK_LMENU,
        VK_LSHIFT, VK_LWIN, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK,
        VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_VOLUME_DOWN, VK_VOLUME_MUTE, VK_VOLUME_UP,
    };
    use windows::Win32::UI::Input::{
        GetRawInputData, GetRawInputDeviceInfoW, RegisterRawInputDevices, HRAWINPUT, RAWINPUT,
        RAWINPUTDEVICE, RAWINPUTHEADER, RIDEV_INPUTSINK, RIDI_PREPARSEDDATA, RID_INPUT,
        RIM_TYPEHID, RIM_TYPEMOUSE,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, ClipCursor, CreateWindowExW, DefWindowProcW, DestroyWindow,
        DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics, KillTimer, RegisterClassW,
        SetCursorPos, SetTimer, SetWindowsHookExW, ShowCursor, TranslateMessage, UnhookWindowsHookEx, HHOOK,
        KBDLLHOOKSTRUCT, LLKHF_EXTENDED, LLKHF_INJECTED, LLMHF_INJECTED, MSLLHOOKSTRUCT, MSG,
        SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
        WH_KEYBOARD_LL, WH_MOUSE_LL, WM_INPUT, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP,
        WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_QUIT,
        WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER, WNDCLASSW,
    };

    const TIMER_ID: usize = 1;

    struct Runtime {
        settings: Arc<Mutex<AppSettings>>,
        ble: Arc<BleHidHandle>,
        lan: Arc<LanServiceHandle>,
        snapshot: Arc<Mutex<InputStateSnapshot>>,
        cmd_rx: std::sync::mpsc::Receiver<InputCommand>,
        stop: Arc<AtomicBool>,
        start_instant: Instant,

        active_id: String,
        active_os: DeviceOs,
        active_transport: DeviceTransport,

        physical_keys: BTreeMap<u32, (u8, u8)>,
        quarantined_keys: BTreeMap<u32, ()>,
        remote_keys: BTreeMap<u32, (u8, u8)>,
        remote_buttons: u8,

        accum_dx: f64,
        accum_dy: f64,
        accum_wheel: i32,
        accum_pan: i32,
        park_pos: POINT,
        cursor_hidden: bool,
        cursor_hide_calls: u32,
        local_exit: Option<(ScreenEdge, f32)>,

        esc_counter: EscapeCounter,
        virtual_cursor: VirtualScreenCursor,
        remote_edge_guard: SustainedEdgeGuard,
        local_edge: Option<ScreenEdge>,
        local_edge_guard: SustainedEdgeGuard,
        last_edge_switch_ms: u64,

        // Hardware Consumer HID tracking + deduplication + Windows volume lock while remote
        preparsed_cache: BTreeMap<isize, Vec<u8>>,
        prev_consumer_usages: BTreeMap<isize, Vec<u16>>,
        last_consumer_tap: Option<(u8, u64)>,
        locked_win_vol: Option<(f32, bool)>,
        guard_win_vol_until_ms: u64,

        // Smart clipboard + LAN clipboard sync (text, PNG images, files)
        last_clip_seq: u32,
        win_clip_fresh_for_ipad: bool,
        cached_win_clip: String,
        clip_sync_seq: u64,
        suppress_clip_hash: Option<(u64, u64)>,
        // Window during which any clipboard change is assumed to be our own
        // write (from a LAN peer / web hub) and must not be re-broadcast.
        suppress_all_clip_until: u64,
        // Last content hash we broadcast, to avoid duplicate echoes.
        last_outbound_clip: Option<(u64, u64)>,

        // Inbound LAN target injection state (when Linux/another PC controls this Windows PC)
        controlled_by_peer: Option<String>,
        controlled_peer_name: Option<String>,
        injected_mods: u8,
        guest_edge_guard: SustainedEdgeGuard,
        guest_last_edge: Option<ScreenEdge>,

        // Secondary BLE relay state (e.g., when Linux controls iPad via Windows BLE hub)
        relay_ble_peer: Option<String>,
        relay_ble_mods: u8,
        relay_ble_keys: BTreeSet<u8>,
        relay_ble_buttons: u8,
        relay_ble_cursor: VirtualScreenCursor,
        relay_ble_guard: SustainedEdgeGuard,
        relay_ble_last_switch_ms: u64,
        allowed_guest_edges: u8,
        relay_ble_allowed_edges: u8,
        pairing_seq: u64,
    }

    thread_local! {
        static AUDIO_ENDPOINT: RefCell<Option<IAudioEndpointVolume>> = const { RefCell::new(None) };
    }

    static RUNTIME_PTR: OnceLock<Mutex<Option<Box<Runtime>>>> = OnceLock::new();

    fn with_runtime<R>(f: impl FnOnce(&mut Runtime) -> R) -> Option<R> {
        let lock = RUNTIME_PTR.get()?;
        let mut guard = lock.lock().ok()?;
        let rt = guard.as_mut()?;
        Some(f(rt))
    }

    fn hash_bytes(bytes: &[u8]) -> u64 {
        let mut h = Sha256::new();
        h.update(bytes);
        let digest = h.finalize();
        u64::from_le_bytes(digest[..8].try_into().unwrap())
    }

    fn hash_clip(c: &ClipboardContent) -> u64 {
        match c {
            ClipboardContent::Text(s) => hash_bytes(s.as_bytes()),
            ClipboardContent::Png(b) => hash_bytes(b),
            ClipboardContent::Files(paths) => {
                let mut h = Sha256::new();
                for p in paths {
                    if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                        h.update(name.as_bytes());
                        h.update(b"\0");
                    }
                }
                let d = h.finalize();
                u64::from_le_bytes(d[..8].try_into().unwrap())
            }
        }
    }

    impl Runtime {
        fn now_ms(&self) -> u64 {
            self.start_instant.elapsed().as_millis() as u64
        }

        fn local_id(&self) -> String {
            self.settings.lock().unwrap().topology.local_id().to_string()
        }

        fn is_remote(&self) -> bool {
            !matches!(self.active_transport, DeviceTransport::LocalHost)
        }

        fn is_remote_ble(&self) -> bool {
            matches!(self.active_transport, DeviceTransport::BluetoothHid)
        }

        fn is_remote_lan(&self) -> bool {
            matches!(self.active_transport, DeviceTransport::LanPeer { .. })
        }

        fn physical_hid_mods(&self) -> u8 {
            self.physical_keys.values().fold(0u8, |acc, v| acc | v.0)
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
                    .should_swap_alt_win(DeviceOs::Windows, self.active_os);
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

        fn snapshot_win_volume(&mut self) {
            let res = AUDIO_ENDPOINT.with(|cell| {
                let mut opt = cell.borrow_mut();
                if opt.is_none() {
                    *opt = get_audio_endpoint();
                }
                if let Some(ep) = opt.as_ref() {
                    unsafe {
                        if let (Ok(vol), Ok(mute)) =
                            (ep.GetMasterVolumeLevelScalar(), ep.GetMute())
                        {
                            return Some((vol, mute.as_bool()));
                        }
                    }
                }
                None
            });
            if res.is_some() {
                self.locked_win_vol = res;
            }
        }

        fn restore_win_volume_if_guarded(&self) {
            if let Some((vol, mute)) = self.locked_win_vol {
                AUDIO_ENDPOINT.with(|cell| {
                    if let Some(ep) = cell.borrow().as_ref() {
                        unsafe {
                            if let (Ok(cur_vol), Ok(cur_mute)) =
                                (ep.GetMasterVolumeLevelScalar(), ep.GetMute())
                            {
                                if (cur_vol - vol).abs() > 0.002 {
                                    let _ = ep.SetMasterVolumeLevelScalar(vol, std::ptr::null());
                                }
                                if cur_mute.as_bool() != mute {
                                    let _ = ep.SetMute(mute, std::ptr::null());
                                }
                            }
                        }
                    }
                });
            }
        }

        fn release_remote_target(&mut self) {
            match self.active_transport {
                DeviceTransport::BluetoothHid => self.ble.release_all(),
                DeviceTransport::LanPeer { .. } => {
                    let _ = self.lan.send_to_device(&self.active_id, LanPacket::Leave);
                }
                DeviceTransport::LocalHost => {}
            }
        }

        fn normalized_cursor_along_edge(&self, edge: Option<ScreenEdge>) -> f32 {
            let Some(e) = edge else { return 0.5 };
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt) }.is_err() {
                return 0.5;
            }
            let Some((l, t, r, b)) = desktop_bounds() else {
                return 0.5;
            };
            let w = (r - l).max(1) as f32;
            let h = (b - t).max(1) as f32;
            match e {
                ScreenEdge::Left | ScreenEdge::Right => ((pt.y - t) as f32 / h).clamp(0.0, 1.0),
                ScreenEdge::Top | ScreenEdge::Bottom => ((pt.x - l) as f32 / w).clamp(0.0, 1.0),
            }
        }

        /// Hides the Windows cursor while a remote device is controlled.
        fn hide_local_cursor(&mut self) {
            if self.cursor_hidden {
                return;
            }
            let mut calls = 0u32;
            // The display counter can be positive from other apps; decrement
            // until the cursor is actually hidden (bounded to stay safe).
            loop {
                let ret = unsafe { ShowCursor(false) };
                calls += 1;
                if ret < 0 || calls >= 16 {
                    break;
                }
            }
            self.cursor_hide_calls = calls;
            self.cursor_hidden = true;
        }

        /// Restores the cursor, balancing exactly the number of hides we issued.
        fn show_local_cursor(&mut self) {
            if !self.cursor_hidden {
                return;
            }
            for _ in 0..self.cursor_hide_calls {
                unsafe {
                    ShowCursor(true);
                }
            }
            self.cursor_hide_calls = 0;
            self.cursor_hidden = false;
        }

        /// Virtual-desktop point on `edge` at normalized position `pos` (0..1).
        fn local_edge_point(edge: ScreenEdge, pos: f32) -> Option<POINT> {
            let (min_x, min_y, max_x, max_y) = desktop_bounds()?;
            let p = pos.clamp(0.0, 1.0);
            let x = min_x + (((max_x - min_x - 1).max(0) as f32) * p) as i32;
            let y = min_y + (((max_y - min_y - 1).max(0) as f32) * p) as i32;
            Some(match edge {
                ScreenEdge::Left => POINT { x: min_x, y },
                ScreenEdge::Right => POINT { x: (max_x - 1).max(min_x), y },
                ScreenEdge::Top => POINT { x, y: min_y },
                ScreenEdge::Bottom => POINT { x, y: (max_y - 1).max(min_y) },
            })
        }

        /// Parks the (hidden) cursor on an edge and clips it there so it cannot
        /// drift or sit visibly in the middle of the desktop.
        fn park_local_cursor(&mut self, edge: Option<ScreenEdge>, pos: f32) {
            let pt = edge
                .and_then(|e| Self::local_edge_point(e, pos))
                .or_else(primary_monitor_center);
            if let Some(pt) = pt {
                self.park_pos = pt;
                unsafe {
                    let _ = SetCursorPos(pt.x, pt.y);
                    let clip = RECT {
                        left: pt.x,
                        top: pt.y,
                        right: pt.x + 1,
                        bottom: pt.y + 1,
                    };
                    let _ = ClipCursor(Some(&clip));
                }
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
            let Some(target) = target else {
                return;
            };

            if matches!(target.transport, DeviceTransport::LocalHost) {
                let entry = from_edge.map(|e| (e.opposite(), from_pos));
                self.return_local_with_entry("Switched back to Windows", entry);
                return;
            }

            match &target.transport {
                DeviceTransport::BluetoothHid => {
                    if !self.ble.is_ready() {
                        self.refresh_snapshot(Some(
                            "Pair & connect iPad in Bluetooth Settings first",
                        ));
                        return;
                    }
                }
                DeviceTransport::LanPeer { host, .. } => {
                    if !self.lan.is_peer_connected(&target.id) {
                        self.refresh_snapshot(Some(&format!(
                            "Waiting for {} ({host}) — open EEAAO with matching PIN on it",
                            target.name
                        )));
                        return;
                    }
                }
                DeviceTransport::LocalHost => {}
            }

            self.release_remote_target();
            self.remote_keys.clear();
            self.remote_buttons = 0;
            self.accum_dx = 0.0;
            self.accum_dy = 0.0;
            self.accum_wheel = 0;
            self.accum_pan = 0;
            self.esc_counter.reset();
            self.remote_edge_guard.reset();
            self.local_edge = None;
            self.local_edge_guard.reset();
            self.last_edge_switch_ms = self.now_ms();

            self.snapshot_win_volume();

            self.quarantined_keys.clear();
            for &k in self.physical_keys.keys() {
                self.quarantined_keys.insert(k, ());
            }

            let was_local = !self.is_remote();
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
            self.active_id = target.id.clone();
            self.active_os = target.os;
            self.active_transport = target.transport.clone();
            // Enter the new target with a clean input state: release any
            // modifier left over on that device (from a previous session or a
            // held switch shortcut) so it cannot turn the first keys into
            // unwanted combos. This is the "keyboard dead right after switch"
            // guard.
            self.release_remote_target();
            applog::info(
                "switch",
                format!(
                    "switch_to -> {} (mods {:02X}, held {})",
                    target.id,
                    self.physical_hid_mods(),
                    self.physical_keys.len()
                ),
            );
            self.virtual_cursor.reset_for_entry(from_edge);

            if matches!(self.active_transport, DeviceTransport::LanPeer { .. }) {
                let edge = from_edge.unwrap_or(ScreenEdge::Right);
                let _ = self.lan.send_to_device(
                    &self.active_id,
                    LanPacket::Enter {
                        from_edge: edge,
                        pos_norm,
                    },
                );
                let _ = self.lan.send_to_device(
                    &self.active_id,
                    LanPacket::ActiveEdges(edge_mask),
                );
            }

            // Hide the local pointer and park it on the exit edge so it never
            // stays visibly stuck in the middle of the desktop while the user
            // is driving another device.
            self.hide_local_cursor();
            if was_local {
                self.park_local_cursor(from_edge, pos_norm);
            }
            self.refresh_snapshot(Some(&format!("Controlling {}", target.name)));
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
                self.show_local_cursor();
                return;
            }
            self.release_remote_target();
            applog::info("switch", format!("return_local: {reason}"));
            self.remote_keys.clear();
            self.remote_buttons = 0;
            self.accum_dx = 0.0;
            self.accum_dy = 0.0;
            self.accum_wheel = 0;
            self.accum_pan = 0;
            self.esc_counter.reset();
            self.remote_edge_guard.reset();
            self.local_edge = None;
            self.local_edge_guard.reset();
            self.guard_win_vol_until_ms = 0;
            self.last_edge_switch_ms = self.now_ms();

            self.active_id = self.local_id();
            self.active_os = DeviceOs::Windows;
            self.active_transport = DeviceTransport::LocalHost;
            self.virtual_cursor.reset_for_entry(None);

            self.show_local_cursor();
            unsafe {
                let _ = ClipCursor(None);
            }

            // Re-enter from the edge/point where control was handed back,
            // falling back to where this PC was last left.
            let restored = entry
                .map(|(e, p)| (e, p.unwrap_or(0.5)))
                .or_else(|| self.local_exit.take());
            self.local_exit = None;
            if let Some((e, p)) = restored {
                if let Some(pt) = Self::local_edge_point(e, p) {
                    self.park_pos = pt;
                    unsafe {
                        let _ = SetCursorPos(pt.x, pt.y);
                    }
                }
            }
            self.refresh_snapshot(Some(reason));
        }

        fn toggle_next(&mut self) {
            if self.is_remote() {
                self.return_local("Returned to Windows via shortcut");
                return;
            }
            let candidates: Vec<(String, DeviceTransport)> = {
                let s = self.settings.lock().unwrap();
                s.topology
                    .devices
                    .iter()
                    .filter(|d| !matches!(d.transport, DeviceTransport::LocalHost))
                    .map(|d| (d.id.clone(), d.transport.clone()))
                    .collect()
            };
            for (id, tr) in candidates {
                match tr {
                    DeviceTransport::BluetoothHid if self.ble.is_ready() => {
                        self.switch_to(&id, None);
                        return;
                    }
                    DeviceTransport::LanPeer { .. } if self.lan.is_peer_connected(&id) => {
                        self.switch_to(&id, None);
                        return;
                    }
                    _ => {}
                }
            }
            self.refresh_snapshot(Some("No connected iPad or LAN peer ready yet"));
        }

        fn send_consumer_tap(&mut self, bit: u8) {
            if bit == 0 || !self.is_remote() {
                return;
            }
            let now = self.now_ms();
            self.last_consumer_tap = Some((bit, now));
            self.guard_win_vol_until_ms = now + 450;
            match self.active_transport {
                DeviceTransport::BluetoothHid if self.ble.is_ready() => {
                    self.ble.send(HidFrame::ConsumerTap(bit));
                }
                DeviceTransport::LanPeer { .. } => {
                    let _ = self.lan.send_to_device(
                        &self.active_id,
                        LanPacket::Consumer { bit, down: true },
                    );
                }
                _ => {}
            }
            self.restore_win_volume_if_guarded();
        }

        fn trigger_remote_consumer(&mut self, bit: u8, from_hid_raw: bool) {
            let now = self.now_ms();
            if !from_hid_raw {
                if let Some((prev_bit, ts)) = self.last_consumer_tap {
                    if prev_bit == bit && now.saturating_sub(ts) <= 35 {
                        self.guard_win_vol_until_ms = now + 450;
                        self.restore_win_volume_if_guarded();
                        return;
                    }
                }
            }
            self.send_consumer_tap(bit);
        }

        fn refresh_win_clipboard_cache(&mut self, mark_fresh_for_ipad: bool) -> bool {
            let now = self.now_ms();
            let suppress_all = now <= self.suppress_all_clip_until;
            let suppress = self
                .suppress_clip_hash
                .is_some_and(|(_, until)| now <= until);
            let sync_lan = self.settings.lock().unwrap().auto_clipboard_sync;

            // 1. Check Windows Explorer CF_HDROP copied files first
            if let Some(files) = clipfiles::read_clipboard_files() {
                let content = ClipboardContent::Files(files);
                let h = hash_clip(&content);
                if suppress_all {
                    return true;
                }
                if suppress && self.suppress_clip_hash.is_some_and(|(sh, _)| sh == h) {
                    return true;
                }
                if sync_lan
                    && !self
                        .last_outbound_clip
                        .is_some_and(|(lh, until)| lh == h && now <= until)
                {
                    self.clip_sync_seq += 1;
                    self.last_outbound_clip = Some((h, now + 3_000));
                    self.lan.broadcast_clipboard(self.clip_sync_seq, content);
                }
                return true;
            }

            // 2. Check plain text (both for iPad Type-Paste & LAN peers)
            if let Ok(mut cb) = arboard::Clipboard::new() {
                if let Ok(text) = cb.get_text() {
                    if !text.is_empty() {
                        let content = ClipboardContent::Text(text.clone());
                        let h = hash_clip(&content);
                        self.cached_win_clip = text;
                        if mark_fresh_for_ipad {
                            self.win_clip_fresh_for_ipad = true;
                        }
                        if suppress_all {
                            return true;
                        }
                        if !(suppress && self.suppress_clip_hash.is_some_and(|(sh, _)| sh == h))
                            && sync_lan
                            && !self
                                .last_outbound_clip
                                .is_some_and(|(lh, until)| lh == h && now <= until)
                        {
                            self.clip_sync_seq += 1;
                            self.last_outbound_clip = Some((h, now + 3_000));
                            self.lan.broadcast_clipboard(self.clip_sync_seq, content);
                        }
                        return true;
                    }
                }
            }

            // 3. Images: the (potentially large) clipboard read + PNG encode is
            //    done on a worker thread so the low-level hook thread never
            //    stalls (which previously made the mouse cursor lag).
            if sync_lan && !suppress_all {
                self.clip_sync_seq += 1;
                let seq = self.clip_sync_seq;
                let lan = Arc::clone(&self.lan);
                let sup = self.suppress_clip_hash.map(|(sh, _)| sh);
                std::thread::spawn(move || {
                    if let Ok(mut cb) = arboard::Clipboard::new() {
                        if let Ok(img) = cb.get_image() {
                            let w = img.width as u32;
                            let h_px = img.height as u32;
                            let rgba = img.bytes.into_owned();
                            if let Some(ib) = image::RgbaImage::from_raw(w, h_px, rgba) {
                                let mut out = std::io::Cursor::new(Vec::new());
                                if ib.write_to(&mut out, image::ImageFormat::Png).is_ok() {
                                    let png = out.into_inner();
                                    let ph = hash_bytes(&png);
                                    if sup != Some(ph) {
                                        applog::info(
                                            "clipboard",
                                            format!(
                                                "broadcast image {w}x{h_px} ({} KB)",
                                                png.len() / 1024
                                            ),
                                        );
                                        lan.broadcast_clipboard(seq, ClipboardContent::Png(png));
                                    }
                                }
                            }
                        }
                    }
                });
                return true;
            }

            false
        }

        fn type_clipboard_to_remote(&mut self) {
            if !self.ble.is_ready() {
                self.refresh_snapshot(Some("Connect iPad over Bluetooth to use Type-Paste"));
                return;
            }
            let text = arboard::Clipboard::new()
                .and_then(|mut cb| cb.get_text())
                .ok()
                .filter(|t| !t.is_empty())
                .or_else(|| {
                    if self.cached_win_clip.is_empty() {
                        None
                    } else {
                        Some(self.cached_win_clip.clone())
                    }
                });
            let Some(text) = text else {
                self.refresh_snapshot(Some(
                    "Windows clipboard has no plain text to type over Bluetooth",
                ));
                return;
            };
            self.cached_win_clip = text.clone();
            self.remote_keys.clear();
            for &k in self.physical_keys.keys() {
                self.quarantined_keys.insert(k, ());
            }
            self.ble
                .send(HidFrame::Keyboard(KeyboardReport::release_all()));
            let limited: String = text.chars().take(1024).collect();
            let count = limited.chars().count();
            self.ble.send(HidFrame::TypeText(limited));
            self.refresh_snapshot(Some(&format!(
                "Typing {count} chars from Windows clipboard to iPad"
            )));
        }

        fn flush_remote_motion(&mut self) {
            if !self.is_remote() {
                return;
            }
            let dx = self.accum_dx.trunc() as i32;
            let dy = self.accum_dy.trunc() as i32;
            self.accum_dx -= dx as f64;
            self.accum_dy -= dy as f64;
            let wheel = self.accum_wheel.clamp(-127, 127);
            let pan = self.accum_pan.clamp(-127, 127);
            self.accum_wheel = 0;
            self.accum_pan = 0;

            if dx == 0 && dy == 0 && wheel == 0 && pan == 0 {
                return;
            }

            match self.active_transport {
                DeviceTransport::BluetoothHid => {
                    self.ble.send(HidFrame::Mouse(MouseReport::build(
                        self.remote_buttons,
                        dx,
                        dy,
                        wheel,
                        pan,
                    )));
                }
                DeviceTransport::LanPeer { .. } => {
                    if dx != 0 || dy != 0 {
                        let _ = self.lan.send_to_device(
                            &self.active_id,
                            LanPacket::MouseRel { dx, dy },
                        );
                    }
                    if wheel != 0 || pan != 0 {
                        let _ = self.lan.send_to_device(
                            &self.active_id,
                            LanPacket::MouseScroll { dx: pan, dy: wheel },
                        );
                    }
                }
                DeviceTransport::LocalHost => {}
            }
        }

        fn flush_remote_keyboard(&self) {
            if !self.is_remote_ble() {
                return;
            }
            let s = self.settings.lock().unwrap();
            let mode = s.layout_mode;
            let target_os = self.active_os;
            drop(s);

            let mut raw_mods = 0u8;
            let mut keys = Vec::with_capacity(6);
            for &(m, u) in self.remote_keys.values() {
                raw_mods |= m;
                if u != 0 {
                    keys.push(u);
                }
            }
            let mapped_mods = remap_modifiers(raw_mods, DeviceOs::Windows, target_os, mode);
            self.ble
                .send(HidFrame::Keyboard(KeyboardReport::build(mapped_mods, &keys)));
        }

        fn handle_key_event(&mut self, vk: u16, scan: u32, extended: bool, key_down: bool) -> bool {
            let id = (vk as u32) | ((extended as u32) << 16);
            let was_down = self.physical_keys.contains_key(&id);
            let mod_bit = modifier_mask_from_vk(vk, scan, extended);

            if key_down {
                let usage = vk_to_hid_usage(vk, scan, extended).unwrap_or(0);
                self.physical_keys.insert(id, (mod_bit, usage));
            } else {
                self.physical_keys.remove(&id);
            }

            if self.quarantined_keys.contains_key(&id) {
                if !key_down {
                    self.quarantined_keys.remove(&id);
                }
                return self.is_remote();
            }

            let now = self.now_ms();
            let mods_now = self.physical_hid_mods();

            if key_down {
                let sc = { self.settings.lock().unwrap().shortcuts.clone() };
                if self.is_remote() {
                    if sc.vol_up.matches_hid(vk, mods_now) {
                        self.send_consumer_tap(ConsumerBits::VOL_UP);
                        return true;
                    }
                    if sc.vol_down.matches_hid(vk, mods_now) {
                        self.send_consumer_tap(ConsumerBits::VOL_DOWN);
                        return true;
                    }
                    if sc.vol_mute.matches_hid(vk, mods_now) {
                        self.send_consumer_tap(ConsumerBits::MUTE);
                        return true;
                    }
                    if sc.play_pause.matches_hid(vk, mods_now) {
                        self.send_consumer_tap(ConsumerBits::PLAY_PAUSE);
                        return true;
                    }
                    if let Some(cbit) = vk_to_consumer_bit(vk) {
                        self.trigger_remote_consumer(cbit, false);
                        return true;
                    }
                }
            }

            if key_down && !was_down {
                if self.is_remote() && self.esc_counter.record_press(vk, now) {
                    self.return_local("Returned to Windows (Esc × 3)");
                    return true;
                }
                if vk != 0x1B {
                    self.esc_counter.reset();
                }

                let (sc, mode, smart_paste) = {
                    let s = self.settings.lock().unwrap();
                    (s.shortcuts.clone(), s.layout_mode, s.smart_auto_paste)
                };
                if sc.return_home.matches_hid(vk, mods_now) && self.is_remote() {
                    self.return_local("Returned to Windows via shortcut");
                    return true;
                }
                if sc.switch_next.matches_hid(vk, mods_now) {
                    self.toggle_next();
                    return true;
                }
                if sc.type_paste.matches_hid(vk, mods_now) && self.is_remote_ble() {
                    self.type_clipboard_to_remote();
                    return true;
                }

                if self.is_remote_ble() && self.active_os.is_apple() {
                    let mapped = remap_modifiers(mods_now, DeviceOs::Windows, self.active_os, mode);
                    let cmd_only = (mapped & 0x88) != 0 && (mapped & !0x88) == 0;
                    let pc_ctrl_only = (mods_now & 0x11) != 0 && (mods_now & !0x11) == 0;
                    if (cmd_only || pc_ctrl_only) && (vk == b'C' as u16 || vk == b'X' as u16) {
                        self.win_clip_fresh_for_ipad = false;
                    } else if smart_paste
                        && vk == b'V' as u16
                        && (pc_ctrl_only || (cmd_only && self.win_clip_fresh_for_ipad))
                    {
                        if cmd_only {
                            self.win_clip_fresh_for_ipad = false;
                        }
                        self.type_clipboard_to_remote();
                        return true;
                    }
                }
            }

            if !self.is_remote() {
                return false;
            }

            if vk_to_consumer_bit(vk).is_some() {
                return true;
            }

            if self.is_remote_lan() {
                let hid_usage = if mod_bit != 0 {
                    0
                } else {
                    vk_to_hid_usage(vk, scan, extended).unwrap_or(0)
                };
                let delivered = self.lan.send_to_device(
                    &self.active_id,
                    LanPacket::Key {
                        source_os: DeviceOs::Windows,
                        hid_usage,
                        hid_mods: mods_now,
                        down: key_down,
                    },
                );
                if !delivered && key_down {
                    applog::warn(
                        "keyboard",
                        format!("LAN key delivery failed; target {} not connected", self.active_id),
                    );
                    if !self.lan.is_peer_connected(&self.active_id) {
                        self.return_local("Peer disconnected — returned to Windows");
                        return false;
                    }
                }
                return true;
            }

            if key_down {
                let usage = if mod_bit != 0 {
                    0
                } else {
                    vk_to_hid_usage(vk, scan, extended).unwrap_or(0)
                };
                self.remote_keys.insert(id, (mod_bit, usage));
            } else {
                self.remote_keys.remove(&id);
            }
            self.flush_remote_keyboard();
            true
        }

        fn handle_mouse_hook(&mut self, msg: u32, info: &MSLLHOOKSTRUCT) -> bool {
            if !self.is_remote() {
                return false;
            }
            let mut btn_ev: Option<(u8, bool)> = None;
            match msg {
                WM_MOUSEMOVE => {
                    unsafe {
                        let _ = SetCursorPos(self.park_pos.x, self.park_pos.y);
                    }
                    return true;
                }
                WM_LBUTTONDOWN => {
                    self.remote_buttons |= 0x01;
                    btn_ev = Some((1, true));
                }
                WM_LBUTTONUP => {
                    self.remote_buttons &= !0x01;
                    btn_ev = Some((1, false));
                }
                WM_RBUTTONDOWN => {
                    self.remote_buttons |= 0x02;
                    btn_ev = Some((2, true));
                }
                WM_RBUTTONUP => {
                    self.remote_buttons &= !0x02;
                    btn_ev = Some((2, false));
                }
                WM_MBUTTONDOWN => {
                    self.remote_buttons |= 0x04;
                    btn_ev = Some((3, true));
                }
                WM_MBUTTONUP => {
                    self.remote_buttons &= !0x04;
                    btn_ev = Some((3, false));
                }
                WM_MOUSEWHEEL => {
                    let delta = ((info.mouseData >> 16) as i16) as i32;
                    let scroll_mul = self.settings.lock().unwrap().scroll_speed;
                    let steps = ((delta as f32 / 120.0) * scroll_mul).round() as i32;
                    self.accum_wheel += if steps == 0 && delta != 0 {
                        delta.signum()
                    } else {
                        steps
                    };
                }
                WM_MOUSEHWHEEL => {
                    let delta = ((info.mouseData >> 16) as i16) as i32;
                    let scroll_mul = self.settings.lock().unwrap().scroll_speed;
                    let steps = ((delta as f32 / 120.0) * scroll_mul).round() as i32;
                    self.accum_pan += if steps == 0 && delta != 0 {
                        delta.signum()
                    } else {
                        steps
                    };
                }
                _ => return false,
            }
            if let Some((btn, down)) = btn_ev {
                match self.active_transport {
                    DeviceTransport::BluetoothHid => {
                        self.ble.send(HidFrame::Mouse(MouseReport::build(
                            self.remote_buttons,
                            0,
                            0,
                            0,
                            0,
                        )));
                    }
                    DeviceTransport::LanPeer { .. } => {
                        let _ = self.lan.send_to_device(
                            &self.active_id,
                            LanPacket::MouseButton { button: btn, down },
                        );
                    }
                    DeviceTransport::LocalHost => {}
                }
            }
            true
        }

        fn current_desktop_edge(&self, only_if_local_neighbor: bool) -> Option<ScreenEdge> {
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt) }.is_err() {
                return None;
            }
            let (min_x, min_y, max_x, max_y) = desktop_bounds()?;
            let s = self.settings.lock().unwrap();
            let edge = s.topology.hit_local_edge(pt.x, pt.y, min_x, min_y, max_x, max_y)?;
            if only_if_local_neighbor {
                let lid = s.topology.local_id();
                if s.topology.step_edge(lid, edge).is_none() {
                    return None;
                }
            }
            Some(edge)
        }

        fn handle_raw_mouse(&mut self, dx: i32, dy: i32) {
            if dx == 0 && dy == 0 {
                return;
            }
            let now = self.now_ms();
            let (role, enabled, ipad_exit_enabled, speed, push_level) = {
                let s = self.settings.lock().unwrap();
                (
                    s.role,
                    s.edge_switching,
                    s.ipad_edge_exit,
                    s.pointer_speed as f64,
                    s.edge_push_level,
                )
            };
            let (local_dist, local_ms, rem_dist, rem_ms) = push_level.thresholds();

            if !self.is_remote() {
                if role != DeviceRole::Server
                    || !enabled
                    || now.saturating_sub(self.last_edge_switch_ms) < 850
                {
                    self.local_edge = None;
                    self.local_edge_guard.reset();
                    return;
                }
                let edge_now = self.current_desktop_edge(true);
                if edge_now != self.local_edge {
                    self.local_edge = edge_now;
                    self.local_edge_guard.reset();
                    return;
                }
                if let Some(edge) = edge_now {
                    if self.local_edge_guard.observe_threshold(
                        edge,
                        dx as f64,
                        dy as f64,
                        now,
                        true,
                        local_ms,
                        local_dist,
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
                return;
            }

            let sdx = (dx as f64) * speed;
            let sdy = (dy as f64) * speed;
            self.accum_dx += sdx;
            self.accum_dy += sdy;

            // Virtual cursor edge tracking applies ONLY to iPad BLE (LAN PCs report exact OS borders via EdgeReturn)
            if self.is_remote_ble() {
                let armed = enabled
                    && ipad_exit_enabled
                    && now.saturating_sub(self.last_edge_switch_ms) >= 900;
                let hit_edge = self.virtual_cursor.advance(sdx, sdy);
                if let Some(edge) = hit_edge {
                    let next = {
                        let s = self.settings.lock().unwrap();
                        s.topology
                            .step_edge(&self.active_id, edge)
                            .map(|d| d.id.clone())
                    };
                    if let Some(next_id) = next {
                        if self.remote_edge_guard.observe_threshold(
                            edge, sdx, sdy, now, armed, rem_ms, rem_dist,
                        ) {
                            let pos = match edge {
                                ScreenEdge::Left | ScreenEdge::Right => {
                                    (self.virtual_cursor.y
                                        / self.virtual_cursor.height.max(1.0))
                                        as f32
                                }
                                ScreenEdge::Top | ScreenEdge::Bottom => {
                                    (self.virtual_cursor.x
                                        / self.virtual_cursor.width.max(1.0))
                                        as f32
                                }
                            }
                            .clamp(0.0, 1.0);
                            self.switch_to_with_pos(&next_id, Some(edge), Some(pos));
                        }
                    } else {
                        self.remote_edge_guard.reset();
                    }
                } else {
                    self.remote_edge_guard.reset();
                }
            }
        }

        fn handle_raw_hid(&mut self, raw_ptr: *const u8, total_size: usize) {
            if !self.is_remote() || total_size < std::mem::size_of::<RAWINPUTHEADER>() {
                return;
            }
            let raw = unsafe { &*(raw_ptr as *const RAWINPUT) };
            let dev_key = raw.header.hDevice.0 as isize;

            if !self.preparsed_cache.contains_key(&dev_key) {
                let mut psize = 0u32;
                unsafe {
                    if GetRawInputDeviceInfoW(
                        Some(raw.header.hDevice),
                        RIDI_PREPARSEDDATA,
                        None,
                        &mut psize,
                    ) != u32::MAX
                        && psize > 0
                        && psize <= 65536
                    {
                        let mut pbuf = vec![0u8; psize as usize];
                        if GetRawInputDeviceInfoW(
                            Some(raw.header.hDevice),
                            RIDI_PREPARSEDDATA,
                            Some(pbuf.as_mut_ptr() as _),
                            &mut psize,
                        ) != u32::MAX
                        {
                            self.preparsed_cache.insert(dev_key, pbuf);
                        }
                    }
                }
            }
            let Some(preparsed_bytes) = self.preparsed_cache.get(&dev_key) else {
                return;
            };
            let preparsed = PHIDP_PREPARSED_DATA(preparsed_bytes.as_ptr() as isize);

            let dw_size_hid = unsafe { raw.data.hid.dwSizeHid as usize };
            let dw_count = unsafe { raw.data.hid.dwCount as usize };
            if dw_size_hid == 0 || dw_count == 0 {
                return;
            }
            let raw_data_ptr = unsafe { std::ptr::addr_of!(raw.data.hid.bRawData) } as usize;
            let data_offset = raw_data_ptr.saturating_sub(raw_ptr as usize);
            if total_size < data_offset + dw_size_hid * dw_count {
                return;
            }
            let raw_reports = unsafe {
                std::slice::from_raw_parts(raw_ptr.add(data_offset), dw_size_hid * dw_count)
            };

            let mut triggered_bits = Vec::new();
            for idx in 0..dw_count {
                let start = idx * dw_size_hid;
                let mut report = raw_reports[start..start + dw_size_hid].to_vec();
                let mut usages = [0u16; 32];
                let mut usage_len = usages.len() as u32;
                let st = unsafe {
                    HidP_GetUsages(
                        HidP_Input,
                        0x0C,
                        None,
                        usages.as_mut_ptr(),
                        &mut usage_len,
                        preparsed,
                        &mut report,
                    )
                };
                if st.0 < 0 {
                    continue;
                }
                let cur: Vec<u16> = usages[..usage_len as usize].to_vec();
                let prev = self.prev_consumer_usages.entry(dev_key).or_default();
                for &u in &cur {
                    if !prev.contains(&u) {
                        if let Some(bit) = hid_consumer_usage_to_bit(u) {
                            triggered_bits.push(bit);
                        }
                    }
                }
                *prev = cur;
            }

            for bit in triggered_bits {
                self.trigger_remote_consumer(bit, true);
            }
        }

        fn reset_relay_ble(&mut self) {
            if self.relay_ble_peer.is_some() {
                self.relay_ble_peer = None;
                self.relay_ble_mods = 0;
                self.relay_ble_keys.clear();
                self.relay_ble_buttons = 0;
                self.relay_ble_cursor = VirtualScreenCursor::default();
                self.relay_ble_guard.reset();
                self.ble.release_all();
            }
        }

        fn handle_lan_inbound(&mut self, ev: LanInboundEvent) {
            use eeaao_net::lan::LanInboundKind;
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
                    if self.is_remote_lan() && self.active_id == ev.peer_id {
                        self.return_local("Peer disconnected — returned to Windows");
                    }
                    if self.controlled_by_peer.as_deref() == Some(&ev.peer_id) {
                        self.force_release_all_mods();
                        self.controlled_by_peer = None;
                        self.controlled_peer_name = None;
                        self.refresh_snapshot(None);
                    }
                    if self.relay_ble_peer.as_deref() == Some(&ev.peer_id) {
                        self.reset_relay_ble();
                    }
                }
                LanInboundKind::HostUnpaired => {
                    if self.is_remote() {
                        self.return_local("Unpaired by host");
                    }
                    self.reset_relay_ble();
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
                    self.refresh_snapshot(Some(
                        "Host unpaired all devices — you can choose a new role",
                    ));
                }
                LanInboundKind::Enter {
                    from_edge,
                    pos_norm,
                } => {
                    // Start every session from a clean modifier state.
                    self.force_release_all_mods();
                    self.controlled_by_peer = Some(ev.peer_id.clone());
                    self.controlled_peer_name = Some(ev.peer_host);
                    self.allowed_guest_edges = 0x0F;
                    self.guest_edge_guard.reset();
                    self.guest_last_edge = None;
                    if let Some((l, t, r, b)) = desktop_bounds() {
                        let enter_edge = from_edge.opposite();
                        let w = (r - l).max(1) as f32;
                        let h = (b - t).max(1) as f32;
                        let (x, y) = match enter_edge {
                            ScreenEdge::Left => (l + 2, t + (pos_norm * h) as i32),
                            ScreenEdge::Right => (r - 3, t + (pos_norm * h) as i32),
                            ScreenEdge::Top => (l + (pos_norm * w) as i32, t + 2),
                            ScreenEdge::Bottom => (l + (pos_norm * w) as i32, b - 3),
                        };
                        unsafe {
                            let _ = SetCursorPos(x, y);
                        }
                    }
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
                    self.refresh_snapshot(Some("LAN controller left Windows"));
                }
                LanInboundKind::MouseRel { dx, dy } => {
                    inject_mouse_rel(dx, dy);
                    if let Some(ref ctrl_id) = self.controlled_by_peer.clone() {
                        let edge_now = self.current_desktop_edge(false);
                        if edge_now != self.guest_last_edge {
                            self.guest_last_edge = edge_now;
                            self.guest_edge_guard.reset();
                        } else if let Some(edge) = edge_now {
                            if (self.allowed_guest_edges & edge.bit()) != 0 {
                                let (dist, ms, _, _) =
                                    self.settings.lock().unwrap().edge_push_level.thresholds();
                                if self.guest_edge_guard.observe_threshold(
                                    edge,
                                    dx as f64,
                                    dy as f64,
                                    now,
                                    true,
                                    ms,
                                    dist,
                                ) {
                                    let pos_norm = self.normalized_cursor_along_edge(Some(edge));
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
                    inject_mouse_button(button, down);
                }
                LanInboundKind::MouseScroll { dx, dy } => {
                    inject_mouse_scroll(dx, dy);
                }
                LanInboundKind::Key {
                    source_os,
                    hid_usage,
                    hid_mods,
                    down,
                } => {
                    let mode = self.settings.lock().unwrap().layout_mode;
                    let mapped_mods = remap_modifiers(hid_mods, source_os, DeviceOs::Windows, mode);
                    self.sync_injected_mods(mapped_mods);
                    if hid_usage != 0 {
                        if let Some((vk, ext)) = hid_usage_to_vk(hid_usage) {
                            inject_vk(vk, ext, down);
                        }
                    }
                }
                LanInboundKind::Consumer { bit, down } => {
                    if down {
                        if let Some(vk) = consumer_bit_to_vk(bit) {
                            inject_vk(vk, false, true);
                            inject_vk(vk, false, false);
                        }
                    }
                }
                LanInboundKind::Clipboard(content) => {
                    let h = hash_clip(&content);
                    self.suppress_clip_hash = Some((h, now + 2200));
                    // Treat the next short window as "our own write" so the
                    // re-encoded image/text is never echoed back to peers.
                    self.suppress_all_clip_until = now + 1500;
                    match content {
                        ClipboardContent::Text(text) => {
                            self.cached_win_clip = text.clone();
                            self.win_clip_fresh_for_ipad = true;
                            std::thread::spawn(move || {
                                if let Ok(mut cb) = arboard::Clipboard::new() {
                                    let _ = cb.set_text(text);
                                }
                            });
                            self.refresh_snapshot(Some("Clipboard text synced from LAN"));
                        }
                        ClipboardContent::Png(png) => {
                            std::thread::spawn(move || {
                                if let Ok(dyn_img) = image::load_from_memory(&png) {
                                    let rgba = dyn_img.to_rgba8();
                                    let (w, h) = rgba.dimensions();
                                    if let Ok(mut cb) = arboard::Clipboard::new() {
                                        let _ = cb.set_image(arboard::ImageData {
                                            width: w as usize,
                                            height: h as usize,
                                            bytes: std::borrow::Cow::Owned(rgba.into_raw()),
                                        });
                                    }
                                }
                            });
                            self.refresh_snapshot(Some("Clipboard image synced from LAN"));
                        }
                        ClipboardContent::Files(paths) => {
                            let n = paths.len();
                            std::thread::spawn(move || {
                                let _ = clipfiles::write_clipboard_files(&paths);
                            });
                            self.refresh_snapshot(Some(&format!(
                                "Copied {n} file(s) from LAN — press Ctrl+V anywhere to paste"
                            )));
                        }
                    }
                }
                LanInboundKind::EdgeReturn { edge, pos_norm } => {
                    if self.is_remote_lan() {
                        let next_id = {
                            let s = self.settings.lock().unwrap();
                            if s.role == DeviceRole::Server {
                                s.topology
                                    .step_edge(&self.active_id, edge)
                                    .map(|d| d.id.clone())
                            } else {
                                None
                            }
                        };
                        if let Some(nid) = next_id {
                            self.switch_to_with_pos(&nid, Some(edge), pos_norm);
                        }
                    }
                }
                LanInboundKind::RelayToTarget { target_id, inner } => {
                    if self.is_remote_ble() {
                        return;
                    }
                    let is_ble_target = {
                        let s = self.settings.lock().unwrap();
                        target_id == "ipad"
                            || s.topology
                                .find(&target_id)
                                .is_some_and(|d| matches!(d.transport, DeviceTransport::BluetoothHid))
                    };
                    if !is_ble_target || !self.ble.is_ready() {
                        return;
                    }
                    match *inner {
                        LanPacket::Enter { from_edge, .. } => {
                            self.relay_ble_peer = Some(ev.peer_id);
                            self.relay_ble_mods = 0;
                            self.relay_ble_keys.clear();
                            self.relay_ble_buttons = 0;
                            self.relay_ble_allowed_edges = 0x0F;
                            self.relay_ble_cursor.reset_for_entry(Some(from_edge));
                            self.relay_ble_guard.reset();
                            self.relay_ble_last_switch_ms = now;
                            self.ble.release_all();
                            self.refresh_snapshot(Some(
                                "iPad controlled from Linux (via Windows BLE bridge)",
                            ));
                        }
                        LanPacket::ActiveEdges(mask) => {
                            self.relay_ble_allowed_edges = mask;
                            self.relay_ble_guard.reset();
                        }
                        LanPacket::Leave => {
                            if self.relay_ble_peer.as_deref() == Some(&ev.peer_id) {
                                self.reset_relay_ble();
                                self.refresh_snapshot(Some("Linux left iPad bridge"));
                            }
                        }
                        LanPacket::MouseRel { dx, dy } => {
                            self.ble.send(HidFrame::Mouse(MouseReport::build(
                                self.relay_ble_buttons,
                                dx,
                                dy,
                                0,
                                0,
                            )));
                            let (enabled, ipad_exit, push_lvl) = {
                                let s = self.settings.lock().unwrap();
                                (s.edge_switching, s.ipad_edge_exit, s.edge_push_level)
                            };
                            let hit_edge = self.relay_ble_cursor.advance(dx as f64, dy as f64);
                            let armed = enabled
                                && ipad_exit
                                && now.saturating_sub(self.relay_ble_last_switch_ms) >= 900;
                            if let Some(edge) = hit_edge {
                                if (self.relay_ble_allowed_edges & edge.bit()) != 0 {
                                    let (_, _, rem_dist, rem_ms) = push_lvl.thresholds();
                                    if self.relay_ble_guard.observe_threshold(
                                        edge,
                                        dx as f64,
                                        dy as f64,
                                        now,
                                        armed,
                                        rem_ms,
                                        rem_dist,
                                    ) {
                                        let pos_norm = match edge {
                                            ScreenEdge::Left | ScreenEdge::Right => {
                                                (self.relay_ble_cursor.y
                                                    / self.relay_ble_cursor.height.max(1.0))
                                                    as f32
                                            }
                                            ScreenEdge::Top | ScreenEdge::Bottom => {
                                                (self.relay_ble_cursor.x
                                                    / self.relay_ble_cursor.width.max(1.0))
                                                    as f32
                                            }
                                        }
                                        .clamp(0.0, 1.0);
                                        let _ = self.lan.send_to_device(
                                            &ev.peer_id,
                                            LanPacket::EdgeReturn {
                                                edge,
                                                pos_norm: Some(pos_norm),
                                            },
                                        );
                                    }
                                } else {
                                    self.relay_ble_guard.reset();
                                }
                            } else {
                                self.relay_ble_guard.reset();
                            }
                        }
                        LanPacket::MouseButton { button, down } => {
                            let mask = match button {
                                1 => 0x01,
                                2 => 0x02,
                                3 => 0x04,
                                _ => 0,
                            };
                            if mask != 0 {
                                if down {
                                    self.relay_ble_buttons |= mask;
                                } else {
                                    self.relay_ble_buttons &= !mask;
                                }
                                self.ble.send(HidFrame::Mouse(MouseReport::build(
                                    self.relay_ble_buttons,
                                    0,
                                    0,
                                    0,
                                    0,
                                )));
                            }
                        }
                        LanPacket::MouseScroll { dx, dy } => {
                            self.ble.send(HidFrame::Mouse(MouseReport::build(
                                self.relay_ble_buttons,
                                0,
                                0,
                                dy,
                                dx,
                            )));
                        }
                        LanPacket::Key {
                            source_os,
                            hid_usage,
                            hid_mods,
                            down,
                        } => {
                            self.relay_ble_mods = hid_mods;
                            if hid_usage != 0 {
                                if down {
                                    self.relay_ble_keys.insert(hid_usage);
                                } else {
                                    self.relay_ble_keys.remove(&hid_usage);
                                }
                            }
                            let (mode, smart_paste) = {
                                let s = self.settings.lock().unwrap();
                                (s.layout_mode, s.smart_auto_paste)
                            };
                            let mapped_mods =
                                remap_modifiers(hid_mods, source_os, DeviceOs::IPadOs, mode);
                            let pc_ctrl_only =
                                (hid_mods & 0x11) != 0 && (hid_mods & !0x11) == 0;
                            let cmd_only =
                                (mapped_mods & 0x88) != 0 && (mapped_mods & !0x88) == 0;
                            if down
                                && (cmd_only || pc_ctrl_only)
                                && (hid_usage == 0x06 || hid_usage == 0x1B)
                            {
                                self.win_clip_fresh_for_ipad = false;
                            }
                            if down
                                && smart_paste
                                && hid_usage == 0x19
                                && self.win_clip_fresh_for_ipad
                                && (pc_ctrl_only || cmd_only)
                            {
                                self.win_clip_fresh_for_ipad = false;
                                self.relay_ble_mods = 0;
                                self.relay_ble_keys.clear();
                                self.type_clipboard_to_remote();
                                return;
                            }
                            let keys: Vec<u8> = self.relay_ble_keys.iter().copied().collect();
                            self.ble.send(HidFrame::Keyboard(KeyboardReport::build(
                                mapped_mods,
                                &keys,
                            )));
                        }
                        LanPacket::Consumer { bit, down } => {
                            if down {
                                self.ble.send(HidFrame::ConsumerTap(bit));
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        /// Cross-checks the tracked modifier keys against the real OS key state.
        /// A dropped low-level hook event can otherwise leave a "phantom" held
        /// modifier that gets stamped onto every forwarded key, making the
        /// remote keyboard look completely dead.
        fn reconcile_physical_mods(&mut self) {
            // (VK, extended) for all eight modifier keys.
            const MODS: [(u16, bool); 8] = [
                (0xA2, false), // VK_LCONTROL
                (0xA3, true),  // VK_RCONTROL
                (0xA0, false), // VK_LSHIFT
                (0xA1, false), // VK_RSHIFT
                (0xA4, false), // VK_LMENU
                (0xA5, true),  // VK_RMENU
                (0x5B, true),  // VK_LWIN
                (0x5C, true),  // VK_RWIN
            ];
            for (vk, ext) in MODS {
                let os_down = unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 };
                let id = (vk as u32) | ((ext as u32) << 16);
                let tracked = self.physical_keys.contains_key(&id);
                if os_down && !tracked {
                    let bit = modifier_mask_from_vk(vk, 0, ext);
                    if bit != 0 {
                        self.physical_keys.insert(id, (bit, 0));
                        applog::warn(
                            "keyboard",
                            format!("reconcile: modifier {vk:02X} down in OS but untracked; re-tracked"),
                        );
                    }
                } else if !os_down && tracked {
                    self.physical_keys.remove(&id);
                    applog::warn(
                        "keyboard",
                        format!("reconcile: modifier {vk:02X} tracked but up in OS; cleared (stuck-modifier guard)"),
                    );
                }
            }
        }

        /// Injects key-up for every modifier and clears bookkeeping. Safe to
        /// call even when nothing is down; guarantees the target OS starts a
        /// session from a clean modifier state.
        fn force_release_all_mods(&mut self) {
            let pairs = [
                (VK_LCONTROL.0, false),
                (VK_RCONTROL.0, true),
                (VK_LSHIFT.0, false),
                (VK_RSHIFT.0, false),
                (VK_LMENU.0, false),
                (VK_RMENU.0, true),
                (VK_LWIN.0, true),
                (VK_RWIN.0, true),
            ];
            for (vk, ext) in pairs {
                inject_vk(vk, ext, false);
            }
            self.injected_mods = 0;
        }

        fn sync_injected_mods(&mut self, target_mods: u8) {
            let pairs = [
                (0x01u8, VK_LCONTROL.0, false),
                (0x10u8, VK_RCONTROL.0, true),
                (0x02u8, VK_LSHIFT.0, false),
                (0x20u8, VK_RSHIFT.0, false),
                (0x04u8, VK_LMENU.0, false),
                (0x40u8, VK_RMENU.0, true),
                (0x08u8, VK_LWIN.0, true),
                (0x80u8, VK_RWIN.0, true),
            ];
            for (bit, vk, ext) in pairs {
                let was = (self.injected_mods & bit) != 0;
                let now = (target_mods & bit) != 0;
                if was != now {
                    inject_vk(vk, ext, now);
                }
            }
            self.injected_mods = target_mods;
        }

        fn poll_timer(&mut self) {
            let mut pending_mouse: Option<LanInboundEvent> = None;
            let flush_pending_mouse = |rt: &mut Self, pm: &mut Option<LanInboundEvent>| {
                if let Some(ev) = pm.take() {
                    rt.handle_lan_inbound(ev);
                }
            };
            while let Ok(cmd) = self.cmd_rx.try_recv() {
                match cmd {
                    InputCommand::LanEvent(mut ev) => {
                        if let eeaao_net::lan::LanInboundKind::MouseRel { dx, dy } = ev.kind {
                            if let Some(ref mut prev) = pending_mouse {
                                if prev.peer_id == ev.peer_id {
                                    if let eeaao_net::lan::LanInboundKind::MouseRel {
                                        dx: pdx,
                                        dy: pdy,
                                    } = prev.kind
                                    {
                                        prev.kind = eeaao_net::lan::LanInboundKind::MouseRel {
                                            dx: pdx + dx,
                                            dy: pdy + dy,
                                        };
                                        continue;
                                    }
                                }
                                flush_pending_mouse(self, &mut pending_mouse);
                            }
                            ev.kind = eeaao_net::lan::LanInboundKind::MouseRel { dx, dy };
                            pending_mouse = Some(ev);
                        } else {
                            flush_pending_mouse(self, &mut pending_mouse);
                            self.handle_lan_inbound(ev);
                        }
                    }
                    other => {
                        flush_pending_mouse(self, &mut pending_mouse);
                        match other {
                            InputCommand::SwitchTo(id) => self.switch_to(&id, None),
                            InputCommand::ReturnLocal(r) => self.return_local(&r),
                            InputCommand::ToggleNext => self.toggle_next(),
                            InputCommand::SendConsumerTap(b) => self.send_consumer_tap(b),
                            InputCommand::TypeClipboard => self.type_clipboard_to_remote(),
                            InputCommand::Shutdown => {
                                self.return_local("Shutting down");
                                self.show_local_cursor();
                                unsafe {
                                    let _ = ClipCursor(None);
                                }
                                self.stop.store(true, Ordering::SeqCst);
                                return;
                            }
                            InputCommand::LanEvent(_) => unreachable!(),
                        }
                    }
                }
            }
            flush_pending_mouse(self, &mut pending_mouse);

            // Keep modifier tracking honest even if a hook event was dropped.
            self.reconcile_physical_mods();

            let now = self.now_ms();

            // Monitor Windows clipboard changes whether local or switching (text/image/files)
            let seq = unsafe { GetClipboardSequenceNumber() };
            if seq != 0 && seq != self.last_clip_seq {
                let first = self.last_clip_seq == 0;
                self.refresh_win_clipboard_cache(first);
                // Always advance, even for content we do not handle, so an
                // unsupported clipboard item (e.g. a copied folder) can never
                // make us re-open the clipboard every single timer tick.
                self.last_clip_seq = seq;
            }

            if self.is_remote() {
                self.flush_remote_motion();
                if now <= self.guard_win_vol_until_ms {
                    self.restore_win_volume_if_guarded();
                }
                return;
            }

            let edge_now = self.current_desktop_edge(true);
            if edge_now != self.local_edge {
                self.local_edge = edge_now;
                self.local_edge_guard.reset();
            }
        }
    }

    fn inject_mouse_rel(dx: i32, dy: i32) {
        let inp = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: 0,
                    dwFlags: MOUSEEVENTF_MOVE,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe {
            SendInput(&[inp], std::mem::size_of::<INPUT>() as i32);
        }
    }

    fn inject_mouse_button(button: u8, down: bool) {
        let flags = match (button, down) {
            (1, true) => MOUSEEVENTF_LEFTDOWN,
            (1, false) => MOUSEEVENTF_LEFTUP,
            (2, true) => MOUSEEVENTF_RIGHTDOWN,
            (2, false) => MOUSEEVENTF_RIGHTUP,
            (3, true) => MOUSEEVENTF_MIDDLEDOWN,
            (3, false) => MOUSEEVENTF_MIDDLEUP,
            _ => return,
        };
        let inp = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe {
            SendInput(&[inp], std::mem::size_of::<INPUT>() as i32);
        }
    }

    fn inject_mouse_scroll(dx: i32, dy: i32) {
        let mut list = Vec::new();
        if dy != 0 {
            list.push(INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: (dy * 120) as u32,
                        dwFlags: MOUSEEVENTF_WHEEL,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
        }
        if dx != 0 {
            list.push(INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: (dx * 120) as u32,
                        dwFlags: MOUSEEVENTF_HWHEEL,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
        }
        if !list.is_empty() {
            unsafe {
                SendInput(&list, std::mem::size_of::<INPUT>() as i32);
            }
        }
    }

    fn inject_vk(vk: u16, extended: bool, down: bool) {
        let mut flags = Default::default();
        if extended {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if !down {
            flags |= KEYEVENTF_KEYUP;
        }
        let inp = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe {
            SendInput(&[inp], std::mem::size_of::<INPUT>() as i32);
        }
    }

    fn consumer_bit_to_vk(bit: u8) -> Option<u16> {
        match bit {
            ConsumerBits::VOL_UP => Some(VK_VOLUME_UP.0),
            ConsumerBits::VOL_DOWN => Some(VK_VOLUME_DOWN.0),
            ConsumerBits::MUTE => Some(VK_VOLUME_MUTE.0),
            ConsumerBits::PLAY_PAUSE => Some(VK_MEDIA_PLAY_PAUSE.0),
            ConsumerBits::NEXT => Some(VK_MEDIA_NEXT_TRACK.0),
            ConsumerBits::PREV => Some(VK_MEDIA_PREV_TRACK.0),
            _ => None,
        }
    }

    fn hid_consumer_usage_to_bit(usage: u16) -> Option<u8> {
        match usage {
            0x00E9 => Some(ConsumerBits::VOL_UP),
            0x00EA => Some(ConsumerBits::VOL_DOWN),
            0x00E2 => Some(ConsumerBits::MUTE),
            0x00CD => Some(ConsumerBits::PLAY_PAUSE),
            0x00B5 => Some(ConsumerBits::NEXT),
            0x00B6 => Some(ConsumerBits::PREV),
            _ => None,
        }
    }

    fn get_audio_endpoint() -> Option<IAudioEndpointVolume> {
        unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let device = enumerator
                .GetDefaultAudioEndpoint(eRender, eMultimedia)
                .ok()?;
            device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()
        }
    }

    fn desktop_bounds() -> Option<(i32, i32, i32, i32)> {
        unsafe {
            let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            if vw > 0 && vh > 0 {
                return Some((vx, vy, vx + vw, vy + vh));
            }
        }
        primary_monitor_bounds()
    }

    fn primary_monitor_bounds() -> Option<(i32, i32, i32, i32)> {
        unsafe {
            let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(hmon, &mut info).as_bool() {
                Some((
                    info.rcMonitor.left,
                    info.rcMonitor.top,
                    info.rcMonitor.right,
                    info.rcMonitor.bottom,
                ))
            } else {
                None
            }
        }
    }

    fn primary_monitor_center() -> Option<POINT> {
        let (l, t, r, b) = primary_monitor_bounds()?;
        Some(POINT {
            x: (l + r) / 2,
            y: (t + b) / 2,
        })
    }

    unsafe extern "system" fn keyboard_hook_proc(
        code: i32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if code >= 0 {
            let kb = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
            let vk = kb.vkCode as u16;
            let is_media_vk = (0xAD..=0xB3).contains(&vk);
            if (kb.flags.0 & LLKHF_INJECTED.0) == 0 || is_media_vk {
                let msg = wparam.0 as u32;
                let key_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
                let key_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
                if key_down || key_up {
                    let ext = (kb.flags.0 & LLKHF_EXTENDED.0) != 0;
                    if let Some(true) =
                        with_runtime(|rt| rt.handle_key_event(vk, kb.scanCode, ext, key_down))
                    {
                        return LRESULT(1);
                    }
                }
            }
        }
        unsafe { CallNextHookEx(Some(HHOOK::default()), code, wparam, lparam) }
    }

    unsafe extern "system" fn mouse_hook_proc(
        code: i32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if code >= 0 {
            let ms = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
            if (ms.flags & LLMHF_INJECTED) == 0 {
                if let Some(true) = with_runtime(|rt| rt.handle_mouse_hook(wparam.0 as u32, ms)) {
                    return LRESULT(1);
                }
            }
        }
        unsafe { CallNextHookEx(Some(HHOOK::default()), code, wparam, lparam) }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_INPUT => {
                let mut size = 0u32;
                let hdr_size = std::mem::size_of::<RAWINPUTHEADER>() as u32;
                unsafe {
                    let _ = GetRawInputData(
                        HRAWINPUT(lparam.0 as _),
                        RID_INPUT,
                        None,
                        &mut size,
                        hdr_size,
                    );
                    if size > 0 && size <= 1024 {
                        let mut buf = vec![0u8; size as usize];
                        if GetRawInputData(
                            HRAWINPUT(lparam.0 as _),
                            RID_INPUT,
                            Some(buf.as_mut_ptr() as _),
                            &mut size,
                            hdr_size,
                        ) != u32::MAX
                        {
                            let raw = &*(buf.as_ptr() as *const RAWINPUT);
                            if raw.header.dwType == RIM_TYPEMOUSE.0 {
                                let dx = raw.data.mouse.lLastX;
                                let dy = raw.data.mouse.lLastY;
                                with_runtime(|rt| rt.handle_raw_mouse(dx, dy));
                            } else if raw.header.dwType == RIM_TYPEHID.0 {
                                with_runtime(|rt| rt.handle_raw_hid(buf.as_ptr(), size as usize));
                            }
                        }
                    }
                }
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == TIMER_ID => {
                let stop = with_runtime(|rt| {
                    rt.poll_timer();
                    rt.stop.load(Ordering::SeqCst)
                })
                .unwrap_or(false);
                if stop {
                    unsafe {
                        windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
                    }
                }
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    pub fn spawn_input_engine(
        settings: AppSettings,
        ble: Arc<BleHidHandle>,
        lan: Arc<LanServiceHandle>,
    ) -> InputEngineHandle {
        let local_id = settings.topology.local_id().to_string();
        let settings_arc = Arc::new(Mutex::new(settings));
        let snapshot_arc = Arc::new(Mutex::new(InputStateSnapshot::default()));
        let (cmd_tx, cmd_rx) = std::sync::mpsc::channel();
        let stop_arc = Arc::new(AtomicBool::new(false));
        let initial_seq = unsafe { GetClipboardSequenceNumber() };
        let initial_clip = arboard::Clipboard::new()
            .and_then(|mut c| c.get_text())
            .unwrap_or_default();

        let rt = Box::new(Runtime {
            settings: Arc::clone(&settings_arc),
            ble,
            lan,
            snapshot: Arc::clone(&snapshot_arc),
            cmd_rx,
            stop: Arc::clone(&stop_arc),
            start_instant: Instant::now(),
            active_id: local_id,
            active_os: DeviceOs::Windows,
            active_transport: DeviceTransport::LocalHost,
            physical_keys: BTreeMap::new(),
            quarantined_keys: BTreeMap::new(),
            remote_keys: BTreeMap::new(),
            remote_buttons: 0,
            accum_dx: 0.0,
            accum_dy: 0.0,
            accum_wheel: 0,
            accum_pan: 0,
            park_pos: POINT { x: 960, y: 540 },
            cursor_hidden: false,
            cursor_hide_calls: 0,
            local_exit: None,
            esc_counter: EscapeCounter::default(),
            virtual_cursor: VirtualScreenCursor::default(),
            remote_edge_guard: SustainedEdgeGuard::default(),
            local_edge: None,
            local_edge_guard: SustainedEdgeGuard::default(),
            last_edge_switch_ms: 0,
            preparsed_cache: BTreeMap::new(),
            prev_consumer_usages: BTreeMap::new(),
            last_consumer_tap: None,
            locked_win_vol: None,
            guard_win_vol_until_ms: 0,
            last_clip_seq: initial_seq,
            win_clip_fresh_for_ipad: !initial_clip.is_empty(),
            cached_win_clip: initial_clip,
            clip_sync_seq: 1,
            suppress_clip_hash: None,
            suppress_all_clip_until: 0,
            last_outbound_clip: None,
            controlled_by_peer: None,
            controlled_peer_name: None,
            injected_mods: 0,
            guest_edge_guard: SustainedEdgeGuard::default(),
            guest_last_edge: None,
            relay_ble_peer: None,
            relay_ble_mods: 0,
            relay_ble_keys: BTreeSet::new(),
            relay_ble_buttons: 0,
            relay_ble_cursor: VirtualScreenCursor::default(),
            relay_ble_guard: SustainedEdgeGuard::default(),
            relay_ble_last_switch_ms: 0,
            allowed_guest_edges: 0x0F,
            relay_ble_allowed_edges: 0x0F,
            pairing_seq: 0,
        });

        let cell = RUNTIME_PTR.get_or_init(|| Mutex::new(None));
        *cell.lock().unwrap() = Some(rt);

        std::thread::Builder::new()
            .name("eeaao-input-pump".into())
            .spawn(move || unsafe {
                let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                // Safety: if a previous run crashed while the cursor was hidden,
                // make sure this session starts with a visible pointer.
                ShowCursor(true);

                let hmod = GetModuleHandleW(None).unwrap_or_default();
                let class_name: Vec<u16> = "EEAAOInputSink\0".encode_utf16().collect();
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(wnd_proc),
                    hInstance: hmod.into(),
                    lpszClassName: PCWSTR(class_name.as_ptr()),
                    ..Default::default()
                };
                RegisterClassW(&wc);
                let hwnd = CreateWindowExW(
                    Default::default(),
                    PCWSTR(class_name.as_ptr()),
                    PCWSTR(class_name.as_ptr()),
                    Default::default(),
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    Some(hmod.into()),
                    None,
                )
                .unwrap_or_default();

                let mouse_rid = [RAWINPUTDEVICE {
                    usUsagePage: 0x01,
                    usUsage: 0x02,
                    dwFlags: RIDEV_INPUTSINK,
                    hwndTarget: hwnd,
                }];
                let _ = RegisterRawInputDevices(
                    &mouse_rid,
                    std::mem::size_of::<RAWINPUTDEVICE>() as u32,
                );

                let consumer_rid = [RAWINPUTDEVICE {
                    usUsagePage: 0x0C,
                    usUsage: 0x01,
                    dwFlags: RIDEV_INPUTSINK,
                    hwndTarget: hwnd,
                }];
                let _ = RegisterRawInputDevices(
                    &consumer_rid,
                    std::mem::size_of::<RAWINPUTDEVICE>() as u32,
                );

                let khook =
                    SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook_proc), None, 0).ok();
                let mhook = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), None, 0).ok();
                SetTimer(Some(hwnd), TIMER_ID, 8, None);

                with_runtime(|r| r.refresh_snapshot(Some("Input hooks & LAN ready")));

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    if msg.message == WM_QUIT {
                        break;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                with_runtime(|r| r.show_local_cursor());
                let _ = ClipCursor(None);
                let _ = KillTimer(Some(hwnd), TIMER_ID);
                if let Some(h) = khook {
                    let _ = UnhookWindowsHookEx(h);
                }
                if let Some(h) = mhook {
                    let _ = UnhookWindowsHookEx(h);
                }
                let _ = DestroyWindow(hwnd);
                if let Some(lock) = RUNTIME_PTR.get() {
                    *lock.lock().unwrap() = None;
                }
                AUDIO_ENDPOINT.with(|cell| {
                    *cell.borrow_mut() = None;
                });
                CoUninitialize();
            })
            .expect("Failed to spawn EEAAO input pump thread");

        InputEngineHandle {
            settings: settings_arc,
            snapshot: snapshot_arc,
            cmd_tx,
            stop: stop_arc,
        }
    }
}

#[cfg(target_os = "windows")]
pub use win_input::spawn_input_engine;

#[cfg(not(target_os = "windows"))]
pub fn spawn_input_engine(
    settings: AppSettings,
    _ble: Arc<BleHidHandle>,
    _lan: Arc<LanServiceHandle>,
) -> InputEngineHandle {
    let (_tx, _rx) = std::sync::mpsc::channel();
    InputEngineHandle {
        settings: Arc::new(Mutex::new(settings)),
        snapshot: Arc::new(Mutex::new(InputStateSnapshot::default())),
        cmd_tx: _tx,
        stop: Arc::new(AtomicBool::new(false)),
    }
}
