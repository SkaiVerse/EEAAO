use crate::keymap::DeviceOs;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScreenEdge {
    Left,
    Right,
    Top,
    Bottom,
}

impl ScreenEdge {
    pub fn opposite(self) -> Self {
        match self {
            ScreenEdge::Left => ScreenEdge::Right,
            ScreenEdge::Right => ScreenEdge::Left,
            ScreenEdge::Top => ScreenEdge::Bottom,
            ScreenEdge::Bottom => ScreenEdge::Top,
        }
    }

    pub fn delta(self) -> (i32, i32) {
        match self {
            ScreenEdge::Left => (-1, 0),
            ScreenEdge::Right => (1, 0),
            ScreenEdge::Top => (0, -1),
            ScreenEdge::Bottom => (0, 1),
        }
    }

    pub fn bit(self) -> u8 {
        match self {
            ScreenEdge::Left => 0x01,
            ScreenEdge::Right => 0x02,
            ScreenEdge::Top => 0x04,
            ScreenEdge::Bottom => 0x08,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceTransport {
    LocalHost,
    BluetoothHid,
    LanPeer { host: String, port: u16 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceNode {
    pub id: String,
    pub name: String,
    pub os: DeviceOs,
    pub transport: DeviceTransport,
    pub col: i32,
    pub row: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenTopology {
    pub devices: Vec<DeviceNode>,
    pub loop_edges: bool,
}

impl Default for ScreenTopology {
    fn default() -> Self {
        Self::default_for_os(DeviceOs::current())
    }
}

impl ScreenTopology {
    pub fn default_for_os(host_os: DeviceOs) -> Self {
        match host_os {
            DeviceOs::Linux => Self {
                devices: vec![
                    DeviceNode {
                        id: "windows".into(),
                        name: "Windows PC".into(),
                        os: DeviceOs::Windows,
                        transport: DeviceTransport::LanPeer {
                            host: "192.168.1.10".into(),
                            port: 24810,
                        },
                        col: -1,
                        row: 0,
                        width: 1920,
                        height: 1080,
                    },
                    DeviceNode {
                        id: "linux".into(),
                        name: "Linux Mint (Hub)".into(),
                        os: DeviceOs::Linux,
                        transport: DeviceTransport::LocalHost,
                        col: 0,
                        row: 0,
                        width: 1366,
                        height: 768,
                    },
                    DeviceNode {
                        id: "ipad".into(),
                        name: "iPad".into(),
                        os: DeviceOs::IPadOs,
                        transport: DeviceTransport::BluetoothHid,
                        col: 1,
                        row: 0,
                        width: 1210,
                        height: 834,
                    },
                ],
                loop_edges: true,
            },
            _ => Self {
                devices: vec![
                    DeviceNode {
                        id: "ipad".into(),
                        name: "iPad".into(),
                        os: DeviceOs::IPadOs,
                        transport: DeviceTransport::BluetoothHid,
                        col: -1,
                        row: 0,
                        width: 1210,
                        height: 834,
                    },
                    DeviceNode {
                        id: "windows".into(),
                        name: "Windows PC (Hub)".into(),
                        os: DeviceOs::Windows,
                        transport: DeviceTransport::LocalHost,
                        col: 0,
                        row: 0,
                        width: 1920,
                        height: 1080,
                    },
                    DeviceNode {
                        id: "linux".into(),
                        name: "Linux Mint".into(),
                        os: DeviceOs::Linux,
                        transport: DeviceTransport::LanPeer {
                            host: "192.168.1.50".into(),
                            port: 24810,
                        },
                        col: 1,
                        row: 0,
                        width: 1366,
                        height: 768,
                    },
                ],
                loop_edges: true,
            },
        }
    }

    pub fn find(&self, id: &str) -> Option<&DeviceNode> {
        self.devices.iter().find(|d| d.id == id)
    }

    pub fn local_device(&self) -> Option<&DeviceNode> {
        self.devices
            .iter()
            .find(|d| matches!(d.transport, DeviceTransport::LocalHost))
    }

    pub fn local_id(&self) -> &str {
        self.local_device()
            .map(|d| d.id.as_str())
            .unwrap_or("windows")
    }

    /// Resolves which device lies across `edge` from `current_id`, supporting arbitrary grid positions
    /// and optional wrap-around looping (e.g. Linux Left <-> iPad <-> Windows <-> Linux Right).
    pub fn step_edge(&self, current_id: &str, edge: ScreenEdge) -> Option<&DeviceNode> {
        let cur = self.find(current_id)?;
        let (dx, dy) = edge.delta();
        let target_col = cur.col + dx;
        let target_row = cur.row + dy;

        if let Some(direct) = self
            .devices
            .iter()
            .find(|d| d.id != cur.id && d.col == target_col && d.row == target_row)
        {
            return Some(direct);
        }

        if !self.loop_edges {
            return None;
        }

        // Wrap around within the same row (for Left/Right) or column (for Top/Bottom)
        match edge {
            ScreenEdge::Left => self
                .devices
                .iter()
                .filter(|d| d.row == cur.row && d.id != cur.id)
                .max_by_key(|d| d.col),
            ScreenEdge::Right => self
                .devices
                .iter()
                .filter(|d| d.row == cur.row && d.id != cur.id)
                .min_by_key(|d| d.col),
            ScreenEdge::Top => self
                .devices
                .iter()
                .filter(|d| d.col == cur.col && d.id != cur.id)
                .max_by_key(|d| d.row),
            ScreenEdge::Bottom => self
                .devices
                .iter()
                .filter(|d| d.col == cur.col && d.id != cur.id)
                .min_by_key(|d| d.row),
        }
    }

    /// Moves `moving_id` to `(target_col, target_row)` (never overlapping the local host).
    /// If another remote device already occupies that cell, swaps their positions cleanly.
    pub fn place_device(&mut self, moving_id: &str, target_col: i32, target_row: i32) {
        let Some(local) = self.local_device().map(|d| (d.id.clone(), d.col, d.row)) else {
            return;
        };
        if moving_id == local.0 || (target_col == local.1 && target_row == local.2) {
            return;
        }
        let Some(src_idx) = self.devices.iter().position(|d| d.id == moving_id) else {
            return;
        };
        let old_pos = (self.devices[src_idx].col, self.devices[src_idx].row);
        if let Some(occ_idx) = self
            .devices
            .iter()
            .position(|d| d.id != moving_id && d.col == target_col && d.row == target_row)
        {
            self.devices[occ_idx].col = old_pos.0;
            self.devices[occ_idx].row = old_pos.1;
        }
        self.devices[src_idx].col = target_col;
        self.devices[src_idx].row = target_row;
    }

    /// Returns which edge on `local_device()` has a neighbor, if any, matched to cursor coordinates.
    pub fn hit_local_edge(&self, x: i32, y: i32, min_x: i32, min_y: i32, max_x: i32, max_y: i32) -> Option<ScreenEdge> {
        if x <= min_x {
            return Some(ScreenEdge::Left);
        }
        if x >= max_x - 1 {
            return Some(ScreenEdge::Right);
        }
        if y <= min_y {
            return Some(ScreenEdge::Top);
        }
        if y >= max_y - 1 {
            return Some(ScreenEdge::Bottom);
        }
        None
    }

    /// Bitmask (`Left=0x01, Right=0x02, Top=0x04, Bottom=0x08`) of edges on `device_id`
    /// that currently transition to another configured device.
    pub fn edge_mask_for(&self, device_id: &str) -> u8 {
        let mut mask = 0u8;
        for edge in [
            ScreenEdge::Left,
            ScreenEdge::Right,
            ScreenEdge::Top,
            ScreenEdge::Bottom,
        ] {
            if self.step_edge(device_id, edge).is_some() {
                mask |= edge.bit();
            }
        }
        mask
    }
}

/// Counts rapid Esc taps (3 presses within 800 ms) for emergency escape back to the main controller.
#[derive(Debug, Default)]
pub struct EscapeCounter {
    count: u8,
    last_tick_ms: u64,
}

impl EscapeCounter {
    pub fn reset(&mut self) {
        self.count = 0;
        self.last_tick_ms = 0;
    }

    pub fn record_press(&mut self, vk: u16, now_ms: u64) -> bool {
        if vk != 0x1B {
            self.count = 0;
            return false;
        }
        if self.last_tick_ms != 0 && now_ms.saturating_sub(self.last_tick_ms) <= 800 {
            self.count = self.count.saturating_add(1);
        } else {
            self.count = 1;
        }
        self.last_tick_ms = now_ms;
        if self.count >= 3 {
            self.count = 0;
            return true;
        }
        false
    }
}

/// Detects sustained outward push on a remote screen (such as iPad BLE absolute-less mouse)
/// to trigger returning across an edge back to Windows or wrapping to the next device.
#[derive(Debug, Default)]
pub struct SustainedEdgeGuard {
    started_ms: Option<u64>,
    last_motion_ms: Option<u64>,
    outward_distance: f64,
    inward_jitter: f64,
}

impl SustainedEdgeGuard {
    pub fn reset(&mut self) {
        self.started_ms = None;
        self.last_motion_ms = None;
        self.outward_distance = 0.0;
        self.inward_jitter = 0.0;
    }

    pub fn observe(&mut self, exit_edge: ScreenEdge, dx: f64, dy: f64, now_ms: u64, armed: bool) -> bool {
        self.observe_threshold(exit_edge, dx, dy, now_ms, armed, 120, 180.0)
    }

    /// Observe relative motion `(dx, dy)` while trying to cross `exit_edge` with customizable
    /// minimum push duration (`min_elapsed_ms`) and accumulated outward distance (`min_distance`).
    pub fn observe_threshold(
        &mut self,
        exit_edge: ScreenEdge,
        dx: f64,
        dy: f64,
        now_ms: u64,
        armed: bool,
        min_elapsed_ms: u64,
        min_distance: f64,
    ) -> bool {
        if !armed {
            self.reset();
            return false;
        }
        if let Some(last) = self.last_motion_ms {
            if now_ms.saturating_sub(last) > 260 {
                self.reset();
            }
        }
        if dx == 0.0 && dy == 0.0 {
            return false;
        }
        let (along, cross) = match exit_edge {
            ScreenEdge::Left => (-dx, dy),
            ScreenEdge::Right => (dx, dy),
            ScreenEdge::Top => (-dy, dx),
            ScreenEdge::Bottom => (dy, dx),
        };
        self.last_motion_ms = Some(now_ms);
        if along <= 0.0 {
            if self.started_ms.is_some() && along >= -2.0 && cross.abs() <= 4.0 {
                self.inward_jitter += -along;
                if self.inward_jitter <= 8.0 {
                    return false;
                }
            }
            self.reset();
            return false;
        }
        if self.started_ms.is_none() {
            self.started_ms = Some(now_ms);
        }
        self.outward_distance += along;
        let elapsed = now_ms.saturating_sub(self.started_ms.unwrap_or(now_ms));
        if elapsed >= min_elapsed_ms && self.outward_distance >= min_distance {
            self.reset();
            return true;
        }
        false
    }
}

/// Tracks an estimated cursor inside a relative-only remote screen (such as iPad BLE HID)
/// so moving across the middle of the iPad never falsely triggers an edge switch.
#[derive(Debug, Clone)]
pub struct VirtualScreenCursor {
    pub width: f64,
    pub height: f64,
    pub x: f64,
    pub y: f64,
    pub active_edge: Option<ScreenEdge>,
}

impl Default for VirtualScreenCursor {
    fn default() -> Self {
        Self {
            width: 2200.0,
            height: 1400.0,
            x: 1100.0,
            y: 700.0,
            active_edge: None,
        }
    }
}

impl VirtualScreenCursor {
    pub fn reset_for_entry(&mut self, from_edge: Option<ScreenEdge>) {
        // Leave a 140-count buffer inside the entered edge so minor jitter upon arrival
        // never triggers an immediate bounce back to the previous screen.
        const ENTRY_BUFFER: f64 = 140.0;
        match from_edge {
            Some(ScreenEdge::Left) => {
                self.x = self.width - ENTRY_BUFFER;
                self.y = self.height * 0.5;
            }
            Some(ScreenEdge::Right) => {
                self.x = ENTRY_BUFFER;
                self.y = self.height * 0.5;
            }
            Some(ScreenEdge::Top) => {
                self.x = self.width * 0.5;
                self.y = self.height - ENTRY_BUFFER;
            }
            Some(ScreenEdge::Bottom) => {
                self.x = self.width * 0.5;
                self.y = ENTRY_BUFFER;
            }
            None => {
                self.x = self.width * 0.5;
                self.y = self.height * 0.5;
            }
        }
        self.active_edge = None;
    }

    /// Advances the virtual cursor by `(dx, dy)`. Returns `Some(edge)` ONLY once the cursor
    /// was already clamped against `edge` on the previous sample (suppressing arrival momentum
    /// and blocking any false switch inside the interior of the screen).
    pub fn advance(&mut self, dx: f64, dy: f64) -> Option<ScreenEdge> {
        let nx = self.x + dx;
        let ny = self.y + dy;

        let h_edge = if nx <= 0.0 {
            self.x = 0.0;
            Some(ScreenEdge::Left)
        } else if nx >= self.width {
            self.x = self.width;
            Some(ScreenEdge::Right)
        } else {
            self.x = nx;
            None
        };

        let v_edge = if ny <= 0.0 {
            self.y = 0.0;
            Some(ScreenEdge::Top)
        } else if ny >= self.height {
            self.y = self.height;
            Some(ScreenEdge::Bottom)
        } else {
            self.y = ny;
            None
        };

        let new_edge = h_edge.or(v_edge);
        if new_edge.is_some() && new_edge == self.active_edge {
            new_edge
        } else {
            self.active_edge = new_edge;
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_three_device_loop_wraps_in_both_directions() {
        let topo = ScreenTopology::default();
        // Middle (Windows) <-> Left (iPad), Middle (Windows) <-> Right (Linux)
        assert_eq!(topo.step_edge("windows", ScreenEdge::Left).unwrap().id, "ipad");
        assert_eq!(topo.step_edge("windows", ScreenEdge::Right).unwrap().id, "linux");

        // Loop edges: far-left iPad Left -> Linux! Far-right Linux Right -> iPad!
        assert_eq!(topo.step_edge("ipad", ScreenEdge::Left).unwrap().id, "linux");
        assert_eq!(topo.step_edge("linux", ScreenEdge::Right).unwrap().id, "ipad");
        assert_eq!(topo.step_edge("ipad", ScreenEdge::Right).unwrap().id, "windows");
        assert_eq!(topo.step_edge("linux", ScreenEdge::Left).unwrap().id, "windows");

        // Disable loop: outer edges stop
        let mut no_loop = topo.clone();
        no_loop.loop_edges = false;
        assert!(no_loop.step_edge("ipad", ScreenEdge::Left).is_none());
        assert!(no_loop.step_edge("linux", ScreenEdge::Right).is_none());

        // Drag-and-drop placement: moving iPad onto Linux swaps them cleanly
        let mut dragged = topo.clone();
        dragged.place_device("ipad", 1, 0);
        assert_eq!(dragged.find("ipad").unwrap().col, 1);
        assert_eq!(dragged.find("linux").unwrap().col, -1);
    }

    #[test]
    fn linux_default_topology_includes_ipad_loop() {
        let topo = ScreenTopology::default_for_os(DeviceOs::Linux);
        assert_eq!(topo.find("windows").unwrap().col, -1);
        assert_eq!(topo.find("linux").unwrap().col, 0);
        assert_eq!(topo.find("ipad").unwrap().col, 1);
        assert_eq!(topo.step_edge("linux", ScreenEdge::Left).unwrap().id, "windows");
        assert_eq!(topo.step_edge("linux", ScreenEdge::Right).unwrap().id, "ipad");
        assert_eq!(topo.step_edge("ipad", ScreenEdge::Right).unwrap().id, "windows");
    }

    #[test]
    fn edge_mask_for_restricts_to_configured_edges_only() {
        let mut topo = ScreenTopology::default_for_os(DeviceOs::Windows);
        topo.loop_edges = false;
        // Linux at (1, 0) has Windows only on its Left edge; Top/Bottom/Right must remain 0
        assert_eq!(topo.edge_mask_for("linux"), ScreenEdge::Left.bit());
        // With loop enabled on row 0, Left & Right wrap, still never Top or Bottom
        topo.loop_edges = true;
        let m = topo.edge_mask_for("linux");
        assert_ne!(m & ScreenEdge::Left.bit(), 0);
        assert_ne!(m & ScreenEdge::Right.bit(), 0);
        assert_eq!(m & ScreenEdge::Top.bit(), 0);
        assert_eq!(m & ScreenEdge::Bottom.bit(), 0);
    }

    #[test]
    fn edge_push_ignores_rest_and_triggers_on_outward_push() {
        let mut guard = SustainedEdgeGuard::default();
        // Zero motion at edge never switches
        assert!(!guard.observe_threshold(ScreenEdge::Right, 0.0, 0.0, 100, true, 35, 44.0));
        // Small accidental bump (10 counts) does not switch
        assert!(!guard.observe_threshold(ScreenEdge::Right, 10.0, 0.0, 120, true, 35, 44.0));
        // Clear outward push past threshold triggers once min_elapsed_ms & distance pass
        assert!(guard.observe_threshold(ScreenEdge::Right, 38.0, 0.0, 160, true, 35, 44.0));
    }

    #[test]
    fn virtual_ipad_cursor_never_switches_in_middle_of_screen() {
        let mut vc = VirtualScreenCursor::default();
        // Entered iPad via Windows Left edge -> starts at width - 140 (2060.0)
        vc.reset_for_entry(Some(ScreenEdge::Left));
        // Move left into the middle of the iPad (-900 -> x = 1160.0)
        assert_eq!(vc.advance(-900.0, 0.0), None);
        // Move right (+500 -> x = 1660.0) inside middle of screen: MUST NOT trigger Right edge!
        assert_eq!(vc.advance(500.0, 0.0), None);
        assert!(vc.x < vc.width);

        // Reach right wall (+700): first arrival clamps at width without firing
        assert_eq!(vc.advance(700.0, 0.0), None);
        // Continued push while already on the right wall reports Right edge
        assert_eq!(vc.advance(80.0, 0.0), Some(ScreenEdge::Right));
    }

    #[test]
    fn triple_escape_triggers_within_800ms() {
        let mut esc = EscapeCounter::default();
        assert!(!esc.record_press(0x1B, 1000));
        assert!(!esc.record_press(0x1B, 1300));
        assert!(esc.record_press(0x1B, 1600));
        // Slow press resets counter
        assert!(!esc.record_press(0x1B, 1700));
        assert!(!esc.record_press(0x1B, 2800));
    }
}
