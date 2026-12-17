#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;

use eeaao_ble_win::{spawn_ble_hid, BleHidHandle};
use eeaao_core::{
    AppSettings, DeviceNode, DeviceOs, DeviceRole, DeviceTransport, EdgePushLevel, LayoutMode,
    Shortcut, APP_VERSION,
};
use eeaao_net::lan::{
    detect_local_interfaces, preferred_pc_lan_ip, spawn_lan_service, LanInboundEvent,
    LanServiceHandle, LocalIdentity, LocalInterface,
};
use eeaao_net::{list_shared_files, spawn_web_hub, WebHubHandle};
use eframe::egui;
use qrcode::QrCode;
use std::io::Read;
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{
    Icon as TrayIconImg, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
};

const LOGO_256_PNG: &[u8] = include_bytes!("../../../assets/logo-256.png");
const LOGO_64_PNG: &[u8] = include_bytes!("../../../assets/logo-64.png");
const WAKE_ADDR: &str = "127.0.0.1:41901";

#[derive(Debug, Clone)]
struct EngineSnapshot {
    active_device_id: String,
    active_device_name: String,
    layout_swapping_active: bool,
    controlled_by_peer: Option<String>,
    paired_host_id: Option<String>,
    paired_host_name: Option<String>,
    pairing_seq: u64,
    last_event: String,
}

enum PlatformEngine {
    #[cfg(target_os = "windows")]
    Win(eeaao_input_win::InputEngineHandle),
    #[cfg(target_os = "linux")]
    Linux(eeaao_input_linux::LinuxEngineHandle),
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    Noop(String),
}

impl PlatformEngine {
    fn spawn(
        settings: AppSettings,
        ble: Arc<BleHidHandle>,
        lan: Arc<LanServiceHandle>,
    ) -> Self {
        #[cfg(target_os = "windows")]
        {
            Self::Win(eeaao_input_win::spawn_input_engine(settings, ble, lan))
        }
        #[cfg(target_os = "linux")]
        {
            let _ = ble;
            Self::Linux(eeaao_input_linux::spawn_linux_engine(settings, lan))
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            let _ = (ble, lan);
            Self::Noop(settings.topology.local_id().to_string())
        }
    }

    fn snapshot(&self) -> EngineSnapshot {
        match self {
            #[cfg(target_os = "windows")]
            Self::Win(h) => {
                let s = h.snapshot();
                EngineSnapshot {
                    active_device_id: s.active_device_id,
                    active_device_name: s.active_device_name,
                    layout_swapping_active: s.layout_swapping_active,
                    controlled_by_peer: s.controlled_by_peer,
                    paired_host_id: s.paired_host_id,
                    paired_host_name: s.paired_host_name,
                    pairing_seq: s.pairing_seq,
                    last_event: s.last_event,
                }
            }
            #[cfg(target_os = "linux")]
            Self::Linux(h) => {
                let s = h.snapshot();
                EngineSnapshot {
                    active_device_id: s.active_device_id,
                    active_device_name: s.active_device_name,
                    layout_swapping_active: s.layout_swapping_active,
                    controlled_by_peer: s.controlled_by_peer,
                    paired_host_id: s.paired_host_id,
                    paired_host_name: s.paired_host_name,
                    pairing_seq: s.pairing_seq,
                    last_event: s.last_event,
                }
            }
            #[cfg(not(any(target_os = "windows", target_os = "linux")))]
            Self::Noop(id) => EngineSnapshot {
                active_device_id: id.clone(),
                active_device_name: "Local Device".into(),
                layout_swapping_active: false,
                controlled_by_peer: None,
                paired_host_id: None,
                paired_host_name: None,
                pairing_seq: 0,
                last_event: "Idle".into(),
            },
        }
    }

    fn switch_to(&self, id: &str) {
        match self {
            #[cfg(target_os = "windows")]
            Self::Win(h) => h.switch_to(id),
            #[cfg(target_os = "linux")]
            Self::Linux(h) => h.switch_to(id),
            #[cfg(not(any(target_os = "windows", target_os = "linux")))]
            Self::Noop(_) => {}
        }
    }

    fn return_local(&self, reason: &str) {
        match self {
            #[cfg(target_os = "windows")]
            Self::Win(h) => h.return_local(reason),
            #[cfg(target_os = "linux")]
            Self::Linux(h) => h.return_local(reason),
            #[cfg(not(any(target_os = "windows", target_os = "linux")))]
            Self::Noop(_) => {}
        }
    }

    fn type_clipboard(&self) {
        match self {
            #[cfg(target_os = "windows")]
            Self::Win(h) => h.type_clipboard(),
            #[cfg(target_os = "linux")]
            Self::Linux(_) => {}
            #[cfg(not(any(target_os = "windows", target_os = "linux")))]
            Self::Noop(_) => {}
        }
    }

    fn handle_lan_event(&self, ev: LanInboundEvent) {
        match self {
            #[cfg(target_os = "windows")]
            Self::Win(h) => h.handle_lan_event(ev),
            #[cfg(target_os = "linux")]
            Self::Linux(h) => h.handle_lan_event(ev),
            #[cfg(not(any(target_os = "windows", target_os = "linux")))]
            Self::Noop(_) => {}
        }
    }

    fn update_settings(&self, s: AppSettings) {
        match self {
            #[cfg(target_os = "windows")]
            Self::Win(h) => h.update_settings(s),
            #[cfg(target_os = "linux")]
            Self::Linux(h) => h.update_settings(s),
            #[cfg(not(any(target_os = "windows", target_os = "linux")))]
            Self::Noop(_) => {}
        }
    }

    fn shutdown(&self) {
        match self {
            #[cfg(target_os = "windows")]
            Self::Win(h) => h.shutdown(),
            #[cfg(target_os = "linux")]
            Self::Linux(h) => h.shutdown(),
            #[cfg(not(any(target_os = "windows", target_os = "linux")))]
            Self::Noop(_) => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Control,
    Keyboard,
    Files,
    Diagnostics,
    Help,
}

struct TrayHolders {
    _tray: Option<TrayIcon>,
}

fn wake_window(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    ctx.request_repaint();
}

struct EeaaoApp {
    _rt: tokio::runtime::Runtime,
    settings: AppSettings,
    ble: Arc<BleHidHandle>,
    lan: Arc<LanServiceHandle>,
    input: Arc<PlatformEngine>,
    hub: Arc<WebHubHandle>,
    tab: Tab,
    logo_tex: Option<egui::TextureHandle>,
    qr_cache: Option<(String, Vec<Vec<bool>>)>,

    new_peer_name: String,
    new_peer_os: DeviceOs,
    new_peer_host: String,
    show_add_peer: bool,
    selected_device_id: String,
    dragging_device: Option<(String, egui::Vec2)>,
    autostart_error: Option<String>,
    last_pairing_seq: u64,
    local_ifaces: Vec<LocalInterface>,
    last_net_refresh: std::time::Instant,
    legacy_sorin_run: Option<String>,
    share_folder_edit: String,
    share_folder_error: Option<String>,
    allow_exit: Arc<AtomicBool>,
    has_tray: bool,
    _tray: TrayHolders,
}

impl EeaaoApp {
    fn new(cc: &eframe::CreationContext<'_>, start_in_background: bool) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("Failed to create Tokio runtime");

        let mut settings = AppSettings::load_or_default();
        settings.auto_start = autostart::is_autostart_enabled();
        if settings.auto_start {
            // Ensure existing v0.4.3 startup entries get upgraded cleanly to `--background`
            let _ = autostart::set_autostart(true);
        }
        let local_dev = settings.topology.local_device().cloned();
        let local_identity = LocalIdentity {
            device_id: local_dev
                .as_ref()
                .map(|d| d.id.clone())
                .unwrap_or_else(|| "host".into()),
            name: local_dev
                .as_ref()
                .map(|d| d.name.clone())
                .unwrap_or_else(|| "EEAAO Node".into()),
            os: DeviceOs::current(),
            role: settings.role,
            screen_w: local_dev.as_ref().map(|d| d.width).unwrap_or(1920),
            screen_h: local_dev.as_ref().map(|d| d.height).unwrap_or(1080),
        };

        let (lan_raw, mut lan_rx) =
            spawn_lan_service(rt.handle(), settings.clone(), local_identity);
        let lan = Arc::new(lan_raw);
        let ble = Arc::new(spawn_ble_hid(rt.handle()));
        let input = Arc::new(PlatformEngine::spawn(
            settings.clone(),
            Arc::clone(&ble),
            Arc::clone(&lan),
        ));

        let input_fwd = Arc::clone(&input);
        rt.spawn(async move {
            while let Some(ev) = lan_rx.recv().await {
                input_fwd.handle_lan_event(ev);
            }
        });

        let hub = Arc::new(spawn_web_hub(
            settings.web_port,
            settings.pin.clone(),
            settings.share_folder.clone(),
        ));
        let logo_tex = load_logo_texture(&cc.egui_ctx);

        let default_sel = settings
            .topology
            .devices
            .iter()
            .find(|d| !matches!(d.transport, DeviceTransport::LocalHost))
            .map(|d| d.id.clone())
            .unwrap_or_else(|| settings.topology.local_id().to_string());

        let open_item = MenuItem::new("Open EEAAO", true, None);
        let back_item = MenuItem::new("Return Control Here", true, None);
        let quit_item = MenuItem::new("Quit EEAAO", true, None);
        let open_id = open_item.id().clone();
        let back_id = back_item.id().clone();
        let quit_id = quit_item.id().clone();

        let menu = Menu::new();
        let _ = menu.append(&open_item);
        let _ = menu.append(&back_item);
        let _ = menu.append(&quit_item);

        let icon_res = load_tray_icon().and_then(|icon| {
            TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_tooltip(format!("EEAAO v{} — Multi-Device Hub", APP_VERSION))
                .with_icon(icon)
                .build()
                .ok()
        });
        let has_tray = icon_res.is_some();
        if start_in_background && !has_tray {
            wake_window(&cc.egui_ctx);
        }
        let allow_exit = Arc::new(AtomicBool::new(false));

        // Background tray + menu listener (keeps working even while window is hidden)
        {
            let ctx_bg = cc.egui_ctx.clone();
            let exit_bg = Arc::clone(&allow_exit);
            let input_bg = Arc::clone(&input);
            let ble_bg = Arc::clone(&ble);
            let lan_bg = Arc::clone(&lan);
            let hub_bg = Arc::clone(&hub);
            std::thread::Builder::new()
                .name("eeaao-tray-bg".into())
                .spawn(move || {
                    while !exit_bg.load(Ordering::SeqCst) {
                        while let Ok(ev) = MenuEvent::receiver().try_recv() {
                            if ev.id == open_id {
                                wake_window(&ctx_bg);
                            } else if ev.id == back_id {
                                input_bg.return_local("Returned via tray menu");
                            } else if ev.id == quit_id {
                                exit_bg.store(true, Ordering::SeqCst);
                                input_bg.shutdown();
                                ble_bg.shutdown();
                                lan_bg.shutdown();
                                hub_bg.shutdown();
                                ctx_bg.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                                ctx_bg.send_viewport_cmd(egui::ViewportCommand::Close);
                                ctx_bg.request_repaint();
                                return;
                            }
                        }
                        while let Ok(tev) = TrayIconEvent::receiver().try_recv() {
                            match tev {
                                TrayIconEvent::Click {
                                    button: MouseButton::Left,
                                    button_state: MouseButtonState::Up,
                                    ..
                                }
                                | TrayIconEvent::DoubleClick {
                                    button: MouseButton::Left,
                                    ..
                                } => {
                                    wake_window(&ctx_bg);
                                }
                                _ => {}
                            }
                        }
                        std::thread::sleep(std::time::Duration::from_millis(80));
                    }
                })
                .ok();
        }

        // Single-instance wakeup listener so re-opening EEAAO brings back the background window
        {
            let ctx_w = cc.egui_ctx.clone();
            let exit_w = Arc::clone(&allow_exit);
            std::thread::Builder::new()
                .name("eeaao-wake".into())
                .spawn(move || {
                    if let Ok(listener) = TcpListener::bind(WAKE_ADDR) {
                        let _ = listener.set_nonblocking(true);
                        while !exit_w.load(Ordering::SeqCst) {
                            match listener.accept() {
                                Ok((mut stream, _)) => {
                                    use std::io::Write;
                                    let _ = stream.set_read_timeout(Some(
                                        std::time::Duration::from_millis(200),
                                    ));
                                    let mut buf = [0u8; 32];
                                    if let Ok(n) = stream.read(&mut buf) {
                                        if buf[..n].starts_with(b"EEAAO_WAKE_V1") {
                                            let _ = stream.write_all(b"EEAAO_WOKEN\n");
                                            wake_window(&ctx_w);
                                        }
                                    }
                                }
                                Err(_) => {
                                    std::thread::sleep(std::time::Duration::from_millis(120));
                                }
                            }
                        }
                    }
                })
                .ok();
        }

        let share_folder_edit = settings.share_folder.display().to_string();
        Self {
            _rt: rt,
            settings,
            ble,
            lan,
            input,
            hub,
            tab: Tab::Control,
            logo_tex,
            qr_cache: None,
            new_peer_name: "Extra PC".into(),
            new_peer_os: DeviceOs::Linux,
            new_peer_host: "192.168.1.51".into(),
            show_add_peer: false,
            selected_device_id: default_sel,
            dragging_device: None,
            autostart_error: None,
            last_pairing_seq: 0,
            local_ifaces: detect_local_interfaces(),
            last_net_refresh: std::time::Instant::now(),
            legacy_sorin_run: autostart::has_legacy_sorin_run_entry(),
            share_folder_edit,
            share_folder_error: None,
            allow_exit,
            has_tray,
            _tray: TrayHolders { _tray: icon_res },
        }
    }

    fn save_and_apply(&mut self) {
        let _ = self.settings.save();
        self.lan.update_settings(self.settings.clone());
        self.input.update_settings(self.settings.clone());
        self.hub
            .update_share_folder(self.settings.share_folder.clone(), self.settings.pin.clone());
    }

    fn choose_role(&mut self, role: DeviceRole) {
        if role == DeviceRole::Server && self.settings.is_paired_to_other_host() {
            return;
        }
        self.settings.role = role;
        if role == DeviceRole::Server {
            self.settings.paired_host_id = None;
            self.settings.paired_host_name = None;
        }
        self.save_and_apply();
    }

    fn unpair_all_and_reset_role(&mut self) {
        self.input.return_local("Host unpaired all devices");
        self.settings.role = DeviceRole::Unselected;
        self.settings.paired_host_id = None;
        self.settings.paired_host_name = None;
        self.save_and_apply();
        self.lan.disconnect_and_unpair_all();
    }

    fn quit_completely(&mut self, ctx: &egui::Context) {
        self.allow_exit.store(true, Ordering::SeqCst);
        self.input.shutdown();
        self.ble.shutdown();
        self.lan.shutdown();
        self.hub.shutdown();
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn qr_matrix(&mut self, url: &str) -> &[Vec<bool>] {
        let needs_rebuild = self
            .qr_cache
            .as_ref()
            .is_none_or(|(cached_u, _)| cached_u != url);
        if needs_rebuild {
            let mut rows = Vec::new();
            if let Ok(code) = QrCode::new(url.as_bytes()) {
                let w = code.width();
                for y in 0..w {
                    let mut row = Vec::with_capacity(w);
                    for x in 0..w {
                        row.push(code[(x, y)] == qrcode::Color::Dark);
                    }
                    rows.push(row);
                }
            }
            self.qr_cache = Some((url.to_string(), rows));
        }
        &self.qr_cache.as_ref().unwrap().1
    }
}

impl Drop for EeaaoApp {
    fn drop(&mut self) {
        self.allow_exit.store(true, Ordering::SeqCst);
        self.input.shutdown();
        self.ble.shutdown();
        self.lan.shutdown();
        self.hub.shutdown();
    }
}

impl eframe::App for EeaaoApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_exit.load(Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_exit.load(Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }

        if self.dragging_device.is_some() {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }

        let ble_snap = self.ble.snapshot();
        let inp_snap = self.input.snapshot();

        if self.last_net_refresh.elapsed() >= std::time::Duration::from_secs(3) {
            self.last_net_refresh = std::time::Instant::now();
            self.local_ifaces = detect_local_interfaces();
            self.hub.refresh_ip();
            self.legacy_sorin_run = autostart::has_legacy_sorin_run_entry();
        }

        if inp_snap.pairing_seq != self.last_pairing_seq {
            self.last_pairing_seq = inp_snap.pairing_seq;
            let was_paired = self.settings.paired_host_id.is_some();
            self.settings.paired_host_id = inp_snap.paired_host_id.clone();
            self.settings.paired_host_name = inp_snap.paired_host_name.clone();
            if was_paired
                && self.settings.paired_host_id.is_none()
                && self.settings.role == DeviceRole::Client
            {
                self.settings.role = DeviceRole::Unselected;
            }
            let _ = self.settings.save();
            self.lan.update_settings(self.settings.clone());
        }

        let local_id = self.settings.topology.local_id().to_string();
        let active_pc_ip = preferred_pc_lan_ip(&self.settings.preferred_local_ip);

        egui::Panel::top("header").show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if let Some(tex) = &self.logo_tex {
                    ui.image((tex.id(), egui::vec2(34.0, 34.0)));
                }
                ui.vertical(|ui| {
                    ui.heading(format!("EEAAO v{}", APP_VERSION));
                    ui.label(
                        egui::RichText::new(format!(
                            "Role: {} · PC LAN IP: {}:{} · PIN: {}",
                            self.settings.role.label(),
                            active_pc_ip,
                            self.settings.lan_port,
                            self.settings.pin
                        ))
                        .small()
                        .weak(),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Quit").clicked() {
                        self.quit_completely(&ctx);
                    }
                    if self.has_tray && ui.small_button("Hide to Tray").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                    }
                    let active_remote = inp_snap.active_device_id != local_id;
                    if active_remote {
                        if ui.button("Back Here").clicked() {
                            self.input.return_local("Returned via button");
                        }
                    } else if self.settings.role == DeviceRole::Server
                        && cfg!(target_os = "windows")
                        && ui
                            .add_enabled(ble_snap.paired_clients > 0, egui::Button::new("Switch to iPad"))
                            .clicked()
                    {
                        self.input.switch_to("ipad");
                    }
                    let (pill_color, pill_text) = if let Some(ctrl) = &inp_snap.controlled_by_peer {
                        (
                            egui::Color32::from_rgb(16, 185, 129),
                            format!("● Controlled by {ctrl}"),
                        )
                    } else if active_remote {
                        (
                            egui::Color32::from_rgb(37, 99, 235),
                            format!("● Controlling: {}", inp_snap.active_device_name),
                        )
                    } else {
                        (
                            egui::Color32::from_rgb(100, 116, 139),
                            format!("● Active: {}", inp_snap.active_device_name),
                        )
                    };
                    ui.colored_label(pill_color, pill_text);
                });
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if self.settings.role != DeviceRole::Unselected {
                    ui.selectable_value(&mut self.tab, Tab::Control, "Control & Loop");
                    ui.selectable_value(&mut self.tab, Tab::Keyboard, "Keyboard & Volume");
                    ui.selectable_value(&mut self.tab, Tab::Files, "Clipboard & Files");
                    ui.selectable_value(&mut self.tab, Tab::Diagnostics, "Diagnostics");
                    ui.selectable_value(&mut self.tab, Tab::Help, "Guide");
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .checkbox(&mut self.settings.auto_start, "Start when PC starts")
                        .changed()
                    {
                        match autostart::set_autostart(self.settings.auto_start) {
                            Ok(()) => {
                                self.autostart_error = None;
                                self.save_and_apply();
                            }
                            Err(e) => {
                                self.settings.auto_start = autostart::is_autostart_enabled();
                                self.autostart_error = Some(e);
                            }
                        }
                    }
                });
            });
            ui.add_space(4.0);
        });

        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                if self.settings.role == DeviceRole::Unselected {
                    self.ui_choose_role_panel(ui);
                } else {
                    match self.tab {
                        Tab::Control => self.ui_control_tab(ui, &ble_snap, &inp_snap),
                        Tab::Keyboard => self.ui_keyboard_tab(ui, &inp_snap),
                        Tab::Files => self.ui_files_tab(ui),
                        Tab::Diagnostics => self.ui_diagnostics_tab(ui),
                        Tab::Help => self.ui_help_tab(ui, &ble_snap),
                    }
                }
            });
        });
    }
}

impl EeaaoApp {
    fn ui_local_ip_selector(&mut self, ui: &mut egui::Ui) {
        if self.local_ifaces.is_empty() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Network adapter on this PC:");
            let is_auto = self.settings.preferred_local_ip.trim().is_empty();
            if ui.selectable_label(is_auto, "Auto (Prefer Wired LAN)").clicked() && !is_auto {
                self.settings.preferred_local_ip.clear();
                self.save_and_apply();
                self.lan.force_reconnect();
            }
            let ifaces = self.local_ifaces.clone();
            for iface in ifaces {
                let selected = self.settings.preferred_local_ip.trim() == iface.ip;
                if ui.selectable_label(selected, &iface.label).clicked() && !selected {
                    self.settings.preferred_local_ip = iface.ip.clone();
                    self.save_and_apply();
                    self.lan.force_reconnect();
                }
            }
        });
    }

    fn ui_choose_role_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(16.0);
        ui.heading("Choose How This Device Works");
        ui.label(
            "Select Server (Host) on the PC whose keyboard & mouse you want to use everywhere, and Client on your other PC(s).",
        );
        ui.add_space(12.0);

        let paired_elsewhere = self.settings.is_paired_to_other_host();
        ui.group(|ui| {
            ui.label(egui::RichText::new("Option 1: Become Server (Host)").strong().size(16.0));
            ui.label("• Use this PC's keyboard, mouse & volume controls across all connected devices.");
            ui.label("• Only the Server can place devices on screen edges, drag the grid, or switch screens.");
            ui.add_space(6.0);
            if paired_elsewhere {
                let hname = self
                    .settings
                    .paired_host_name
                    .as_deref()
                    .unwrap_or("Host");
                ui.colored_label(
                    egui::Color32::from_rgb(245, 158, 11),
                    format!("Locked: Already paired to Host '{hname}'. The Host must click 'Unpair All Devices' first."),
                );
            }
            if ui
                .add_enabled(!paired_elsewhere, egui::Button::new("Become Server (Host)"))
                .clicked()
            {
                self.choose_role(DeviceRole::Server);
            }
        });

        ui.add_space(12.0);
        ui.group(|ui| {
            ui.label(egui::RichText::new("Option 2: Become Client").strong().size(16.0));
            ui.label("• Let the Server PC control this PC's mouse & keyboard cleanly.");
            ui.label("• Screen grid and edge settings stay locked (grayed out) and managed by the Server.");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Server IP (optional if Server connects to you):");
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.settings.client_server_ip)
                            .desired_width(140.0),
                    )
                    .changed()
                {
                    let _ = self.settings.save();
                }
            });
            ui.add_space(4.0);
            if ui.button("Become Client").clicked() {
                self.choose_role(DeviceRole::Client);
            }
        });

        ui.add_space(12.0);
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.label("Shared PIN:");
                if ui
                    .add(egui::TextEdit::singleline(&mut self.settings.pin).desired_width(80.0))
                    .changed()
                {
                    self.save_and_apply();
                }
                ui.weak(format!(
                    "Active PC LAN IP: {}",
                    preferred_pc_lan_ip(&self.settings.preferred_local_ip)
                ));
            });
            ui.add_space(4.0);
            self.ui_local_ip_selector(ui);
        });
    }

    fn ui_control_tab(
        &mut self,
        ui: &mut egui::Ui,
        ble: &eeaao_ble_win::BleSnapshot,
        inp: &EngineSnapshot,
    ) {
        let lan_peers = self.lan.peer_statuses();
        let connected_lan_count = lan_peers.iter().filter(|p| p.connected).count();
        let is_server = self.settings.role == DeviceRole::Server;

        if let Some(legacy_cmd) = self.legacy_sorin_run.clone() {
            ui.group(|ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        egui::Color32::from_rgb(245, 158, 11),
                        format!(
                            "⚠ Legacy 'Sorin' startup entry detected ({legacy_cmd}) — remove it so Sorin doesn't grab Bluetooth/mouse after reboot:"
                        ),
                    );
                    if ui.small_button("Remove 'Sorin' from Startup").clicked() {
                        if autostart::remove_legacy_sorin_run_entry().is_ok() {
                            self.legacy_sorin_run = None;
                        }
                    }
                });
            });
            ui.add_space(6.0);
        }

        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("Role: {}", self.settings.role.label())).strong(),
                );
                if is_server {
                    if ui.button("Unpair All Devices & Change Role").clicked() {
                        self.unpair_all_and_reset_role();
                    }
                } else {
                    let can_become_server = !self.settings.is_paired_to_other_host();
                    if ui
                        .add_enabled(
                            can_become_server,
                            egui::Button::new("Switch to Server (Host)"),
                        )
                        .clicked()
                    {
                        self.choose_role(DeviceRole::Server);
                    }
                    if !can_become_server {
                        let hname = self
                            .settings
                            .paired_host_name
                            .as_deref()
                            .unwrap_or("Host");
                        ui.colored_label(
                            egui::Color32::from_rgb(245, 158, 11),
                            format!("Locked by Host '{hname}' (Host must unpair all first)"),
                        );
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if connected_lan_count > 0 {
                        let conn_ips: Vec<String> = lan_peers
                            .iter()
                            .filter(|p| p.connected)
                            .map(|p| p.host.clone())
                            .collect();
                        ui.colored_label(
                            egui::Color32::from_rgb(56, 189, 248),
                            format!("● Connected ({})", conn_ips.join(", ")),
                        );
                    } else {
                        ui.weak(format!("LAN listening on port {}", self.settings.lan_port));
                    }
                    if cfg!(target_os = "windows") {
                        if ble.paired_clients > 0 {
                            ui.colored_label(
                                egui::Color32::from_rgb(16, 185, 129),
                                "● iPad BLE Ready   ",
                            );
                        } else {
                            ui.label(format!("iPad: {}   ", ble.status_text));
                        }
                    }
                });
            });
            ui.add_space(4.0);
            self.ui_local_ip_selector(ui);
            if !is_server {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Server IP (enforced, blank = auto-prefer LAN):");
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut self.settings.client_server_ip)
                                .desired_width(135.0),
                        )
                        .changed()
                    {
                        self.save_and_apply();
                    }
                    if ui.small_button("Apply & Reconnect").clicked() {
                        self.save_and_apply();
                        self.lan.force_reconnect();
                    }
                    if !self.settings.client_server_ip.trim().is_empty()
                        && ui.small_button("Auto").clicked()
                    {
                        self.settings.client_server_ip.clear();
                        self.save_and_apply();
                        self.lan.force_reconnect();
                    }
                });
                let found_servers: Vec<_> = self
                    .lan
                    .discovered_peers()
                    .into_iter()
                    .filter(|p| p.role == DeviceRole::Server)
                    .collect();
                if !found_servers.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.weak("Detected Server IPs:");
                        for srv in found_servers {
                            let tag = if srv.ip.starts_with("10.") || srv.ip.starts_with("172.") {
                                "LAN"
                            } else {
                                "Wi-Fi/Net"
                            };
                            let selected = self.settings.client_server_ip.trim() == srv.ip;
                            if ui
                                .selectable_label(
                                    selected,
                                    format!("Connect {} ({tag}: {})", srv.name, srv.ip),
                                )
                                .clicked()
                            {
                                self.settings.client_server_ip = srv.ip.clone();
                                self.save_and_apply();
                                self.lan.force_reconnect();
                            }
                        }
                    });
                }
            } else {
                let found_clients: Vec<_> = self
                    .lan
                    .discovered_peers()
                    .into_iter()
                    .filter(|p| p.role == DeviceRole::Client)
                    .collect();
                if !found_clients.is_empty() {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.weak("Found on LAN:");
                        for cli in found_clients {
                            let tag = if cli.ip.starts_with("10.") || cli.ip.starts_with("172.") {
                                "LAN"
                            } else {
                                "Wi-Fi/Net"
                            };
                            if ui
                                .small_button(format!(
                                    "Use {} ({} · {tag}: {})",
                                    cli.name,
                                    cli.os.label(),
                                    cli.ip
                                ))
                                .clicked()
                            {
                                if let Some(existing) =
                                    self.settings.topology.devices.iter_mut().find(|d| {
                                        matches!(&d.transport, DeviceTransport::LanPeer { .. })
                                            && (d.os == cli.os || d.id == cli.device_id)
                                    })
                                {
                                    existing.transport = DeviceTransport::LanPeer {
                                        host: cli.ip.clone(),
                                        port: cli.lan_port,
                                    };
                                    self.selected_device_id = existing.id.clone();
                                } else {
                                    let mut col = 1;
                                    while self
                                        .settings
                                        .topology
                                        .devices
                                        .iter()
                                        .any(|d| d.col == col && d.row == 0)
                                    {
                                        col += 1;
                                    }
                                    let id = cli.device_id.clone();
                                    self.settings.topology.devices.push(DeviceNode {
                                        id: id.clone(),
                                        name: cli.name.clone(),
                                        os: cli.os,
                                        transport: DeviceTransport::LanPeer {
                                            host: cli.ip.clone(),
                                            port: cli.lan_port,
                                        },
                                        col,
                                        row: 0,
                                        width: 1366,
                                        height: 768,
                                    });
                                    self.selected_device_id = id;
                                }
                                self.save_and_apply();
                                self.lan.force_reconnect();
                            }
                        }
                    });
                }
            }
            if let Some(err) = &ble.last_error {
                ui.colored_label(egui::Color32::from_rgb(239, 68, 68), err);
            } else if is_server && cfg!(target_os = "windows") && ble.paired_clients == 0 {
                ui.label(
                    egui::RichText::new(format!(
                        "iPad BLE: {} (on iPad open Settings -> Bluetooth and tap your PC name)",
                        ble.status_text
                    ))
                    .small()
                    .weak(),
                );
            }
            if let Some(err) = &self.autostart_error {
                ui.colored_label(
                    egui::Color32::from_rgb(239, 68, 68),
                    format!("Autostart error: {err}"),
                );
            }
            let lan_diag = self.lan.lan_diagnostic();
            ui.label(
                egui::RichText::new(format!(
                    "Active: {}  |  {}  |  {}",
                    inp.active_device_name, lan_diag, inp.last_event
                ))
                .small()
                .weak(),
            );
        });

        ui.add_space(10.0);
        if !is_server {
            ui.colored_label(
                egui::Color32::from_rgb(148, 163, 184),
                "Client Mode: Screen grid, edge switching, and device connections are managed by the Server and grayed out here.",
            );
        }
        ui.add_enabled_ui(is_server, |ui| {
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Screen Grid & Loop").strong());
                let mut changed = false;
                changed |= ui
                    .checkbox(&mut self.settings.edge_switching, "Push edge to switch")
                    .changed();
                if cfg!(target_os = "windows") {
                    changed |= ui
                        .checkbox(&mut self.settings.ipad_edge_exit, "iPad edge exit")
                        .changed();
                }
                egui::ComboBox::from_id_salt("edge_push_lvl")
                    .selected_text(self.settings.edge_push_level.label())
                    .width(105.0)
                    .show_ui(ui, |ui| {
                        for lvl in [EdgePushLevel::Light, EdgePushLevel::Normal, EdgePushLevel::Firm] {
                            changed |= ui
                                .selectable_value(&mut self.settings.edge_push_level, lvl, lvl.label())
                                .changed();
                        }
                    });
                changed |= ui
                    .checkbox(&mut self.settings.topology.loop_edges, "Loop edges")
                    .changed();
                if changed {
                    self.save_and_apply();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("+ Add device").clicked() {
                        self.show_add_peer = !self.show_add_peer;
                    }
                });
            });

            if self.show_add_peer {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Name:");
                    ui.add(egui::TextEdit::singleline(&mut self.new_peer_name).desired_width(90.0));
                    egui::ComboBox::from_id_salt("new_os")
                        .selected_text(self.new_peer_os.label())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.new_peer_os, DeviceOs::Linux, "Linux");
                            ui.selectable_value(&mut self.new_peer_os, DeviceOs::Windows, "Windows");
                            ui.selectable_value(&mut self.new_peer_os, DeviceOs::MacOs, "macOS");
                            if ui
                                .selectable_value(&mut self.new_peer_os, DeviceOs::IPadOs, "iPad / iOS")
                                .clicked()
                                && self.new_peer_name == "Extra PC"
                            {
                                self.new_peer_name = "iPad".into();
                            }
                        });
                    if self.new_peer_os != DeviceOs::IPadOs {
                        ui.label("IP:");
                        ui.add(egui::TextEdit::singleline(&mut self.new_peer_host).desired_width(105.0));
                    } else {
                        ui.weak("Bluetooth HID (or via Windows bridge)");
                    }
                    if ui.button("Add to Grid").clicked() {
                        let mut col = 1;
                        while self
                            .settings
                            .topology
                            .devices
                            .iter()
                            .any(|d| d.col == col && d.row == 0)
                        {
                            col += 1;
                        }
                        let (id, name, transport, w, h) = if self.new_peer_os == DeviceOs::IPadOs {
                            let id = if self.settings.topology.find("ipad").is_none() {
                                "ipad".to_string()
                            } else {
                                format!("ipad_{}", self.settings.topology.devices.len() + 1)
                            };
                            let nm = if self.new_peer_name.trim().is_empty() {
                                "iPad".to_string()
                            } else {
                                self.new_peer_name.clone()
                            };
                            (id, nm, DeviceTransport::BluetoothHid, 1210, 834)
                        } else {
                            let id = format!("peer_{}", self.settings.topology.devices.len() + 1);
                            (
                                id,
                                self.new_peer_name.clone(),
                                DeviceTransport::LanPeer {
                                    host: self.new_peer_host.clone(),
                                    port: self.settings.lan_port,
                                },
                                1366,
                                768,
                            )
                        };
                        self.settings.topology.devices.push(DeviceNode {
                            id: id.clone(),
                            name,
                            os: self.new_peer_os,
                            transport,
                            col,
                            row: 0,
                            width: w,
                            height: h,
                        });
                        self.selected_device_id = id;
                        self.show_add_peer = false;
                        self.save_and_apply();
                    }
                });
            }

            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(
                    "Drag any device tile to any edge or chain multiple PCs (Windows, Linux, macOS) + iPad.",
                )
                .small()
                .weak(),
            );

            let canvas_w = ui.available_width().max(540.0);
            let canvas_h = 250.0;
            let (canvas_rect, _) =
                ui.allocate_exact_size(egui::vec2(canvas_w, canvas_h), egui::Sense::hover());
            let painter = ui.painter_at(canvas_rect);

            painter.rect_filled(canvas_rect, 12.0, egui::Color32::from_rgb(13, 19, 33));
            painter.rect_stroke(
                canvas_rect,
                12.0,
                egui::Stroke::new(1.0, egui::Color32::from_rgb(30, 41, 59)),
                egui::StrokeKind::Inside,
            );
            let step = 22.0;
            let mut gx = canvas_rect.left() + 16.0;
            while gx < canvas_rect.right() - 10.0 {
                let mut gy = canvas_rect.top() + 16.0;
                while gy < canvas_rect.bottom() - 10.0 {
                    painter.circle_filled(
                        egui::pos2(gx, gy),
                        1.1,
                        egui::Color32::from_rgb(38, 50, 72),
                    );
                    gy += step;
                }
                gx += step;
            }

            let cell_w = 138.0;
            let cell_h = 84.0;
            let (min_c, max_c, min_r, max_r) = self.settings.topology.devices.iter().fold(
                (0i32, 0i32, 0i32, 0i32),
                |(mc, xc, mr, xr), d| (mc.min(d.col), xc.max(d.col), mr.min(d.row), xr.max(d.row)),
            );
            let mid_c = (min_c + max_c) as f32 * 0.5;
            let mid_r = (min_r + max_r) as f32 * 0.5;
            let origin = canvas_rect.center() - egui::vec2(mid_c * cell_w, mid_r * cell_h);

            let tile_size_for = |dev: &DeviceNode| -> egui::Vec2 {
                if matches!(dev.transport, DeviceTransport::LocalHost) {
                    egui::vec2(124.0, 68.0)
                } else {
                    egui::vec2(110.0, 56.0)
                }
            };

            let devs_snapshot = self.settings.topology.devices.clone();
            for (i, a) in devs_snapshot.iter().enumerate() {
                for b in devs_snapshot.iter().skip(i + 1) {
                    let dc = b.col - a.col;
                    let dr = b.row - a.row;
                    let ac = origin + egui::vec2(a.col as f32 * cell_w, a.row as f32 * cell_h);
                    let bc = origin + egui::vec2(b.col as f32 * cell_w, b.row as f32 * cell_h);
                    let glow = egui::Stroke::new(3.5, egui::Color32::from_rgb(245, 158, 11));
                    if dr == 0 && dc.abs() == 1 {
                        let x = (ac.x + bc.x) * 0.5;
                        painter.line_segment(
                            [egui::pos2(x, ac.y - 24.0), egui::pos2(x, ac.y + 24.0)],
                            glow,
                        );
                    } else if dc == 0 && dr.abs() == 1 {
                        let y = (ac.y + bc.y) * 0.5;
                        painter.line_segment(
                            [egui::pos2(ac.x - 42.0, y), egui::pos2(ac.x + 42.0, y)],
                            glow,
                        );
                    }
                }
            }

            let mut drop_target: Option<(String, i32, i32)> = None;
            let mut drop_done: Option<(String, i32, i32)> = None;
            if let Some((ref drag_id, grab_off)) = self.dragging_device {
                if let Some(ptr) = ui.ctx().input(|i| i.pointer.interact_pos()) {
                    let c_pos = ptr + grab_off;
                    let mut sc = ((c_pos.x - origin.x) / cell_w).round() as i32;
                    let mut sr = ((c_pos.y - origin.y) / cell_h).round() as i32;
                    sc = sc.clamp(-3, 3);
                    sr = sr.clamp(-2, 2);
                    let local_pos = self
                        .settings
                        .topology
                        .local_device()
                        .map(|d| (d.col, d.row))
                        .unwrap_or((0, 0));
                    if (sc, sr) == local_pos {
                        let lc = origin
                            + egui::vec2(local_pos.0 as f32 * cell_w, local_pos.1 as f32 * cell_h);
                        let rel = c_pos - lc;
                        if rel.x.abs() >= rel.y.abs() {
                            sc += if rel.x >= 0.0 { 1 } else { -1 };
                        } else {
                            sr += if rel.y >= 0.0 { 1 } else { -1 };
                        }
                    }
                    drop_target = Some((drag_id.clone(), sc, sr));

                    let slot_center = origin + egui::vec2(sc as f32 * cell_w, sr as f32 * cell_h);
                    let ghost = egui::Rect::from_center_size(slot_center, egui::vec2(112.0, 58.0));
                    painter.rect_filled(
                        ghost,
                        9.0,
                        egui::Color32::from_rgba_unmultiplied(245, 158, 11, 35),
                    );
                    painter.rect_stroke(
                        ghost,
                        9.0,
                        egui::Stroke::new(1.8, egui::Color32::from_rgb(245, 158, 11)),
                        egui::StrokeKind::Inside,
                    );
                }
            }

            for dev in &devs_snapshot {
                let sz = tile_size_for(dev);
                let home_center = origin + egui::vec2(dev.col as f32 * cell_w, dev.row as f32 * cell_h);
                let is_dragging_this = self
                    .dragging_device
                    .as_ref()
                    .is_some_and(|(id, _)| id == &dev.id);
                let draw_center = if is_dragging_this {
                    ui.ctx()
                        .input(|i| i.pointer.interact_pos())
                        .zip(self.dragging_device.as_ref().map(|(_, o)| *o))
                        .map(|(p, o)| p + o)
                        .unwrap_or(home_center)
                } else {
                    home_center
                };

                let interact_rect = egui::Rect::from_center_size(home_center, sz);
                let resp = ui.interact(
                    interact_rect,
                    ui.scope_id().with(("grid_dev", &dev.id)),
                    if matches!(dev.transport, DeviceTransport::LocalHost) {
                        egui::Sense::click()
                    } else {
                        egui::Sense::click_and_drag()
                    },
                );

                if resp.clicked() {
                    self.selected_device_id = dev.id.clone();
                }
                if resp.drag_started() {
                    self.selected_device_id = dev.id.clone();
                    if let Some(pos) = resp.interact_pointer_pos() {
                        self.dragging_device = Some((dev.id.clone(), home_center - pos));
                    } else {
                        self.dragging_device = Some((dev.id.clone(), egui::Vec2::ZERO));
                    }
                }
                if resp.drag_stopped() {
                    if let Some((did, sc, sr)) = &drop_target {
                        if did == &dev.id {
                            drop_done = Some((did.clone(), *sc, *sr));
                        }
                    }
                    self.dragging_device = None;
                }

                let box_rect = egui::Rect::from_center_size(draw_center, sz);
                let is_active = dev.id == inp.active_device_id;
                let is_selected = dev.id == self.selected_device_id;
                let lan_ok = self.lan.is_peer_connected(&dev.id);
                let bridge_ok = !cfg!(target_os = "windows")
                    && self.lan.find_connected_peer_by_os(DeviceOs::Windows).is_some();

                let (fill, stroke_col) = match &dev.transport {
                    DeviceTransport::LocalHost => (
                        if is_active {
                            egui::Color32::from_rgb(24, 34, 56)
                        } else {
                            egui::Color32::from_rgb(20, 29, 48)
                        },
                        if is_active {
                            egui::Color32::from_rgb(96, 165, 250)
                        } else {
                            egui::Color32::from_rgb(71, 85, 105)
                        },
                    ),
                    DeviceTransport::BluetoothHid => (
                        if is_active {
                            egui::Color32::from_rgb(217, 119, 6)
                        } else if bridge_ok || ble.paired_clients > 0 {
                            egui::Color32::from_rgb(180, 95, 18)
                        } else {
                            egui::Color32::from_rgb(60, 42, 26)
                        },
                        if bridge_ok && !cfg!(target_os = "windows") {
                            egui::Color32::from_rgb(56, 189, 248)
                        } else {
                            egui::Color32::from_rgb(251, 191, 36)
                        },
                    ),
                    DeviceTransport::LanPeer { .. } => (
                        if is_active {
                            egui::Color32::from_rgb(37, 99, 235)
                        } else if lan_ok {
                            egui::Color32::from_rgb(15, 76, 92)
                        } else {
                            egui::Color32::from_rgb(30, 41, 59)
                        },
                        if lan_ok {
                            egui::Color32::from_rgb(56, 189, 248)
                        } else {
                            egui::Color32::from_rgb(100, 116, 139)
                        },
                    ),
                };

                painter.rect_filled(box_rect, 9.0, fill);
                painter.rect_stroke(
                    box_rect,
                    9.0,
                    egui::Stroke::new(
                        if is_selected || is_dragging_this { 2.2 } else { 1.3 },
                        if is_selected { egui::Color32::WHITE } else { stroke_col },
                    ),
                    egui::StrokeKind::Inside,
                );
                painter.text(
                    box_rect.center() - egui::vec2(0.0, 8.0),
                    egui::Align2::CENTER_CENTER,
                    &dev.name,
                    egui::FontId::proportional(13.5),
                    egui::Color32::WHITE,
                );
                let sub_lbl = match &dev.transport {
                    DeviceTransport::LocalHost => format!("{} × {} · This PC", dev.width, dev.height),
                    DeviceTransport::BluetoothHid => {
                        if ble.paired_clients > 0 {
                            "iPadOS · Ready".into()
                        } else if !cfg!(target_os = "windows") {
                            if bridge_ok {
                                "iPadOS · Via Windows".into()
                            } else {
                                "iPadOS · Needs Windows".into()
                            }
                        } else {
                            "iPadOS · Not Paired".into()
                        }
                    }
                    DeviceTransport::LanPeer { host, .. } => {
                        if lan_ok {
                            format!("● {} · Connected", dev.os.label())
                        } else {
                            format!("{} · {host}", dev.os.label())
                        }
                    }
                };
                painter.text(
                    box_rect.center() + egui::vec2(0.0, 10.0),
                    egui::Align2::CENTER_CENTER,
                    sub_lbl,
                    egui::FontId::proportional(10.0),
                    egui::Color32::from_rgb(226, 232, 240),
                );
            }

            if let Some((did, sc, sr)) = drop_done {
                self.settings.topology.place_device(&did, sc, sr);
                self.save_and_apply();
            }

            ui.add_space(6.0);
            let mut changed = false;
            let mut do_reconnect = false;
            let mut remove_idx = None;
            let mut switch_target = None;
            let bridge_ok = !cfg!(target_os = "windows")
                && self.lan.find_connected_peer_by_os(DeviceOs::Windows).is_some();
            if let Some(idx) = self
                .settings
                .topology
                .devices
                .iter()
                .position(|d| d.id == self.selected_device_id)
            {
                let dev = &mut self.settings.topology.devices[idx];
                let dev_id_clone = dev.id.clone();
                let is_connected_lan = matches!(dev.transport, DeviceTransport::LanPeer { .. })
                    && self.lan.is_peer_connected(&dev_id_clone);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Selected:").weak());
                    ui.label(egui::RichText::new(&dev.name).strong());
                    ui.label(format!("({}) at ({}, {})", dev.os.label(), dev.col, dev.row));
                    if let DeviceTransport::LanPeer { host, port } = &mut dev.transport {
                        ui.label("IP:");
                        changed |= ui
                            .add(egui::TextEdit::singleline(host).desired_width(115.0))
                            .changed();
                        ui.label("Port:");
                        changed |= ui.add(egui::DragValue::new(port)).changed();
                        if ui.small_button("Reconnect").clicked() {
                            changed = true;
                            do_reconnect = true;
                        }
                        if is_connected_lan && ui.small_button("Switch Here").clicked() {
                            switch_target = Some(dev_id_clone.clone());
                        }
                        if ui.small_button("Remove").clicked() {
                            remove_idx = Some(idx);
                        }
                    } else if matches!(dev.transport, DeviceTransport::BluetoothHid) {
                        if (ble.paired_clients > 0 || bridge_ok)
                            && ui.small_button("Switch Here").clicked()
                        {
                            switch_target = Some(dev_id_clone.clone());
                        }
                        if ui.small_button("Remove").clicked() {
                            remove_idx = Some(idx);
                        }
                        ui.weak("· Drag on grid to place edge or loop");
                    } else {
                        ui.weak(format!(
                            "· Share this PC's IP ({}) with other PCs",
                            preferred_pc_lan_ip(&self.settings.preferred_local_ip)
                        ));
                    }
                });
            }
            if let Some(tid) = switch_target {
                self.input.switch_to(&tid);
            }
            if let Some(i) = remove_idx {
                self.settings.topology.devices.remove(i);
                self.selected_device_id = self.settings.topology.local_id().to_string();
                changed = true;
            }
            if changed {
                self.save_and_apply();
            }
            if do_reconnect {
                self.lan.force_reconnect();
            }
        });
        });
    }

    fn ui_keyboard_tab(&mut self, ui: &mut egui::Ui, inp: &EngineSnapshot) {
        let is_server = self.settings.role == DeviceRole::Server;
        ui.add_enabled_ui(is_server, |ui| {
        ui.group(|ui| {
            ui.label(egui::RichText::new("Keyboard Layout Mode (Auto Mac ↔ PC)").strong());
            ui.horizontal(|ui| {
                let mut changed = false;
                changed |= ui
                    .selectable_value(
                        &mut self.settings.layout_mode,
                        LayoutMode::Auto,
                        LayoutMode::Auto.label(),
                    )
                    .changed();
                changed |= ui
                    .selectable_value(
                        &mut self.settings.layout_mode,
                        LayoutMode::ForceMac,
                        LayoutMode::ForceMac.label(),
                    )
                    .changed();
                changed |= ui
                    .selectable_value(
                        &mut self.settings.layout_mode,
                        LayoutMode::ForcePc,
                        LayoutMode::ForcePc.label(),
                    )
                    .changed();
                if changed {
                    self.save_and_apply();
                }
            });
            ui.label(
                "When Apple layout swap is active: Ctrl → Control (^), Win → Option (⌥), Alt → Command (⌘).",
            );
            ui.label(format!(
                "Currently swapping on active target: {}",
                if inp.layout_swapping_active {
                    "YES (Mac/iPad mode)"
                } else {
                    "NO (PC mode)"
                }
            ));
        });
        });

        ui.add_space(10.0);
        ui.group(|ui| {
            ui.label(egui::RichText::new("Edge Push, Clipboard Sync & Pointer Speed").strong());
            let mut changed = false;
            ui.add_enabled_ui(is_server, |ui| {
                changed |= ui
                    .add(
                        egui::Slider::new(&mut self.settings.pointer_speed, 0.3..=2.5)
                            .text("Pointer speed"),
                    )
                    .changed();
                changed |= ui
                    .add(
                        egui::Slider::new(&mut self.settings.scroll_speed, 0.3..=3.0)
                            .text("Scroll speed"),
                    )
                    .changed();
                ui.horizontal(|ui| {
                    ui.label("Edge push strength:");
                    for lvl in [EdgePushLevel::Light, EdgePushLevel::Normal, EdgePushLevel::Firm] {
                        changed |= ui
                            .selectable_value(&mut self.settings.edge_push_level, lvl, lvl.label())
                            .changed();
                    }
                });
            });
            changed |= ui
                .checkbox(
                    &mut self.settings.auto_clipboard_sync,
                    "Auto Clipboard & File Copy/Paste across PCs (Windows ↔ Linux ↔ macOS via Ctrl+C / Ctrl+V)",
                )
                .changed();
            changed |= ui
                .checkbox(
                    &mut self.settings.smart_auto_paste,
                    "Smart Auto-Paste on iPad (Ctrl+V / Alt+V types Windows clipboard over Bluetooth)",
                )
                .changed();

            ui.separator();
            ui.label("Switch Next / Connected Device:");
            changed |= shortcut_picker(ui, "sw_next", &mut self.settings.shortcuts.switch_next);
            ui.label("Return to This PC (or Esc × 3 emergency):");
            changed |= shortcut_picker(ui, "ret_home", &mut self.settings.shortcuts.return_home);
            ui.label("Bluetooth Type-Paste (type PC clipboard to iPad anytime):");
            changed |= shortcut_picker(ui, "tp_paste", &mut self.settings.shortcuts.type_paste);
            ui.label(
                "Keyboard Volume Knob / Fn+F11/F12 affect whichever device has your cursor; backup hotkeys:",
            );
            ui.horizontal(|ui| {
                ui.label("Vol +:");
                changed |= shortcut_picker(ui, "vol_up", &mut self.settings.shortcuts.vol_up);
                ui.label("Vol -:");
                changed |= shortcut_picker(ui, "vol_dn", &mut self.settings.shortcuts.vol_down);
                ui.label("Mute:");
                changed |= shortcut_picker(ui, "vol_mt", &mut self.settings.shortcuts.vol_mute);
            });

            if changed {
                self.save_and_apply();
            }
        });
    }

    fn ui_files_tab(&mut self, ui: &mut egui::Ui) {
        let url = self.hub.ipad_url();
        let raw_url = self.hub.raw_url();
        ui.group(|ui| {
            ui.label(egui::RichText::new("PC ↔ PC Encrypted Clipboard & File Copy/Paste").strong());
            ui.label(
                "• Copy text, screenshots, or files (Ctrl+C in Windows Explorer or Linux Nemo) on one connected PC, move to another PC, and press Ctrl+V directly!",
            );
            ui.label(
                egui::RichText::new(format!(
                    "Received copied files are staged automatically in: {}",
                    self.lan.clip_drop_dir().display()
                ))
                .small()
                .weak(),
            );
        });

        ui.add_space(10.0);
        ui.group(|ui| {
            ui.label(egui::RichText::new("iPad Clipboard Sync").strong());
            ui.label(
                "• PC → iPad: Copy text on PC (Ctrl+C), move cursor to iPad, press Ctrl+V (or Ctrl+Shift+V) to type over Bluetooth.",
            );
            ui.label(
                "• iPad → PC (Apple Shortcuts / no Safari): Standard iPadOS blocks reading iPad clipboard via Bluetooth alone; use this Apple Shortcut URL (POST clipboard):",
            );
            ui.horizontal(|ui| {
                ui.code(&raw_url);
                if ui.button("Copy Shortcut URL").clicked() {
                    ui.ctx().copy_text(raw_url.clone());
                }
            });
        });

        ui.add_space(10.0);
        ui.group(|ui| {
            ui.label(egui::RichText::new("Wi-Fi File Server (iPad & LAN Browsers)").strong());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label("Scan on iPad Camera or open in Safari (supports Add to Home Screen):");
                    ui.code(&url);
                    ui.horizontal(|ui| {
                        if ui.button("Copy Link").clicked() {
                            ui.ctx().copy_text(url.clone());
                        }
                        if cfg!(target_os = "windows") && ui.button("Type-Paste Clipboard to iPad").clicked() {
                            self.input.type_clipboard();
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Shared PIN (also secures LAN PC connections):");
                        if ui
                            .add(egui::TextEdit::singleline(&mut self.settings.pin).desired_width(70.0))
                            .changed()
                        {
                            self.save_and_apply();
                        }
                    });
                });

                let matrix = self.qr_matrix(&url).to_vec();
                if !matrix.is_empty() {
                    let size = 148.0;
                    let (qrect, _) =
                        ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
                    let p = ui.painter_at(qrect);
                    p.rect_filled(qrect, 6.0, egui::Color32::WHITE);
                    let n = matrix.len() as f32;
                    let pad = 8.0;
                    let cell = (size - pad * 2.0) / n;
                    for (y, row) in matrix.iter().enumerate() {
                        for (x, &dark) in row.iter().enumerate() {
                            if dark {
                                let r = egui::Rect::from_min_size(
                                    qrect.min + egui::vec2(pad + x as f32 * cell, pad + y as f32 * cell),
                                    egui::vec2(cell + 0.3, cell + 0.3),
                                );
                                p.rect_filled(r, 0.0, egui::Color32::BLACK);
                            }
                        }
                    }
                }
            });
        });

        ui.add_space(10.0);
        ui.group(|ui| {
            ui.label(egui::RichText::new("Shared Folder (Wi-Fi File Server)").strong());
            ui.horizontal(|ui| {
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.share_folder_edit)
                        .desired_width(300.0)
                        .hint_text("Pick a folder to share"),
                );
                let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.button("Browse…").clicked() {
                    let start = self.settings.share_folder.clone();
                    if let Some(dir) = rfd::FileDialog::new()
                        .set_title("Choose the EEAAO shared folder")
                        .set_directory(&start)
                        .pick_folder()
                    {
                        self.share_folder_edit = dir.display().to_string();
                        self.apply_share_folder();
                    }
                }
                if ui.button("Apply").clicked() || enter {
                    self.apply_share_folder();
                }
                if ui.button("Use Default").clicked() {
                    self.share_folder_edit =
                        eeaao_core::config::default_share_folder().display().to_string();
                    self.apply_share_folder();
                }
                if ui.button("Open Folder").clicked() {
                    let folder = self.settings.share_folder.clone();
                    #[cfg(target_os = "windows")]
                    let _ = std::process::Command::new("explorer.exe").arg(&folder).spawn();
                    #[cfg(target_os = "linux")]
                    let _ = std::process::Command::new("xdg-open").arg(&folder).spawn();
                }
            });
            if let Some(err) = self.share_folder_error.clone() {
                ui.colored_label(egui::Color32::from_rgb(220, 38, 38), err);
            }
            ui.separator();
            let folder = self.settings.share_folder.clone();
            let files = list_shared_files(&folder);
            if files.is_empty() {
                ui.weak("No files in shared folder yet.");
            } else {
                for f in files.iter().take(15) {
                    ui.label(format!("• {} ({} KB)", f.name, (f.size + 1023) / 1024));
                }
            }
            let recent = self.hub.recent_transfers();
            if !recent.is_empty() {
                ui.separator();
                ui.label(egui::RichText::new("Recent Activity:").small().strong());
                for item in recent.iter().take(6) {
                    ui.label(egui::RichText::new(&item.summary).small());
                }
            }
        });
    }

    fn apply_share_folder(&mut self) {
        let raw = self.share_folder_edit.trim().to_string();
        if raw.is_empty() {
            self.share_folder_error = Some("Folder path is empty.".into());
            return;
        }
        let path = std::path::PathBuf::from(&raw);
        if !path.exists() {
            if let Err(e) = std::fs::create_dir_all(&path) {
                self.share_folder_error = Some(format!("Cannot create folder: {e}"));
                return;
            }
        }
        if !path.is_dir() {
            self.share_folder_error = Some("That path is not a folder.".into());
            return;
        }
        self.share_folder_error = None;
        self.settings.share_folder = path.clone();
        self.share_folder_edit = path.display().to_string();
        self.save_and_apply();
        eeaao_core::applog::info("files", format!("shared folder set to {}", path.display()));
    }

    fn ui_diagnostics_tab(&self, ui: &mut egui::Ui) {
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Anomaly Log").strong());
                if let Some(p) = eeaao_core::applog::current_path() {
                    ui.label(egui::RichText::new(p.display().to_string()).small().weak());
                }
                if ui.button("Open Log Folder").clicked() {
                    let dir = eeaao_core::applog::default_log_dir();
                    #[cfg(target_os = "windows")]
                    let _ = std::process::Command::new("explorer.exe").arg(&dir).spawn();
                    #[cfg(target_os = "linux")]
                    let _ = std::process::Command::new("xdg-open").arg(&dir).spawn();
                }
            });
            ui.label(
                egui::RichText::new(format!(
                    "{} entries this session. Clipboard, keyboard and switch anomalies are logged here.",
                    eeaao_core::applog::entry_count()
                ))
                .small(),
            );
        });
        ui.add_space(6.0);
        egui::ScrollArea::vertical().show(ui, |ui| {
            let entries = eeaao_core::applog::recent(400);
            if entries.is_empty() {
                ui.weak("No log entries yet.");
                return;
            }
            for e in entries.iter().rev() {
                let color = match e.level {
                    "ERROR" => egui::Color32::from_rgb(220, 38, 38),
                    "WARN" => egui::Color32::from_rgb(217, 119, 6),
                    _ => egui::Color32::from_rgb(100, 116, 139),
                };
                ui.colored_label(color, egui::RichText::new(e.line()).monospace().small());
            }
        });
    }

    fn ui_help_tab(&self, ui: &mut egui::Ui, ble: &eeaao_ble_win::BleSnapshot) {
        ui.group(|ui| {
            ui.label(egui::RichText::new("Quick Setup Guide").strong());
            ui.label("1. Connecting PCs (Windows ↔ Linux ↔ Multiple PCs): Run EEAAO on both machines on the same Wi-Fi/LAN with the same PIN, enter the other PC's IP on any tile in the grid, and push off the edge!");
            ui.label("2. Loop of 3+ Devices: With Loop edges checked, arrange iPad ↔ Windows ↔ Linux in a line or grid and sweep straight around the circle.");
            ui.label("3. PC ↔ PC Clipboard & Files: Copy text, images, or files (Ctrl+C in Explorer/Nemo) on one PC and press Ctrl+V directly on the other PC.");
            ui.label("4. Mac/iPad Keys: Leave Layout Mode on Auto so Alt becomes Command (⌘) and Win becomes Option (⌥) only on Apple targets.");
            ui.label("5. Safety Escapes: Press Ctrl + Shift + Q or Esc three times quickly anytime to return input to your controller.");
            ui.add_space(6.0);
            ui.label(format!(
                "Diagnostics: PC IP={}:{}, Web IP={}:{}, BLE Ready={}, LAN Connected={}",
                preferred_pc_lan_ip(&self.settings.preferred_local_ip),
                self.settings.lan_port,
                self.hub.current_ip(),
                self.hub.port,
                ble.paired_clients > 0,
                self.lan.peer_statuses().iter().filter(|p| p.connected).count()
            ));
        });
    }
}

fn shortcut_picker(ui: &mut egui::Ui, id: &str, sc: &mut Shortcut) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt(format!("{id}_mods"))
            .selected_text(match sc.mods {
                3 => "Ctrl + Alt",
                6 => "Ctrl + Shift",
                5 => "Alt + Shift",
                7 => "Ctrl + Alt + Shift",
                2 => "Ctrl",
                1 => "Alt",
                _ => "Custom",
            })
            .show_ui(ui, |ui| {
                for (m, lbl) in [
                    (6u8, "Ctrl + Shift"),
                    (3u8, "Ctrl + Alt"),
                    (5u8, "Alt + Shift"),
                    (7u8, "Ctrl + Alt + Shift"),
                    (2u8, "Ctrl"),
                    (1u8, "Alt"),
                ] {
                    changed |= ui.selectable_value(&mut sc.mods, m, lbl).changed();
                }
            });

        egui::ComboBox::from_id_salt(format!("{id}_key"))
            .selected_text(eeaao_core::config::vk_name(sc.vk))
            .show_ui(ui, |ui| {
                for ch in b'A'..=b'Z' {
                    let vk = ch as u16;
                    changed |= ui
                        .selectable_value(&mut sc.vk, vk, (ch as char).to_string())
                        .changed();
                }
                for f in 1u16..=12 {
                    let vk = 0x6F + f;
                    changed |= ui
                        .selectable_value(&mut sc.vk, vk, format!("F{f}"))
                        .changed();
                }
            });
    });
    changed
}

fn load_logo_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let img = image::load_from_memory(LOGO_64_PNG).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let cimg = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture("eeaao_logo", cimg, egui::TextureOptions::LINEAR))
}

fn load_viewport_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(LOGO_256_PNG).ok()?.to_rgba8();
    Some(egui::IconData {
        rgba: img.as_raw().to_vec(),
        width: img.width(),
        height: img.height(),
    })
}

fn load_tray_icon() -> Option<TrayIconImg> {
    let img = image::load_from_memory(LOGO_64_PNG).ok()?.to_rgba8();
    TrayIconImg::from_rgba(img.as_raw().to_vec(), img.width(), img.height()).ok()
}

fn wake_existing_instance() -> bool {
    use std::io::{Read, Write};
    let Ok(addr) = WAKE_ADDR.parse() else {
        return false;
    };
    let Ok(mut stream) =
        std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(200))
    else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(250)));
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_millis(250)));
    if stream.write_all(b"EEAAO_WAKE_V1\n").is_err() {
        return false;
    }
    let mut ack = [0u8; 32];
    if let Ok(n) = stream.read(&mut ack) {
        return ack[..n].starts_with(b"EEAAO_WOKEN");
    }
    false
}

fn main() -> eframe::Result {
    let log_path = eeaao_core::applog::init_default();
    eeaao_core::applog::info("app", format!("EEAAO v{} starting", APP_VERSION));
    eeaao_core::applog::info("app", format!("log file: {}", log_path.display()));
    if wake_existing_instance() {
        return Ok(());
    }
    let start_in_background = std::env::args().any(|a| a == "--background");
    let title = format!("EEAAO v{}", APP_VERSION);
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(&title)
        .with_visible(!start_in_background)
        .with_inner_size([790.0, 680.0])
        .with_min_inner_size([640.0, 520.0]);
    if let Some(icon) = load_viewport_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        &title,
        options,
        Box::new(move |cc| Ok(Box::new(EeaaoApp::new(cc, start_in_background)))),
    )
}
