use chacha20poly1305::aead::Aead;
use chacha20poly1305::{ChaCha20Poly1305, KeyInit, Nonce};
use eeaao_core::{
    default_clip_drop_dir, sanitize_clip_filename, AppSettings, ClipboardContent, DeviceOs,
    DeviceRole, DeviceTransport, HandshakeInit, LanFileMeta, LanPacket, LanPeerStatus, ScreenEdge,
    LAN_PROTOCOL_VERSION,
};
use rand::rngs::OsRng;
use rand::RngCore;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::sync::{mpsc, Notify};
use x25519_dalek::{EphemeralSecret, PublicKey};

const MAX_FRAME_LEN: usize = 32 * 1024 * 1024;
const FILE_CHUNK_BYTES: usize = 256 * 1024;
pub const DISCOVERY_UDP_PORT: u16 = 24811;
static NEXT_TRANSFER_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_SESSION_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalInterface {
    pub ip: String,
    pub label: String,
    pub is_wired_lan: bool,
}

#[derive(Debug, Clone)]
struct ActiveSession {
    id: u64,
    key_id: String,
    local_ip: String,
    peer_host: String,
    cancel: Arc<Notify>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct LanBeacon {
    app: String,
    device_id: String,
    name: String,
    os: DeviceOs,
    role: DeviceRole,
    lan_port: u16,
}

#[derive(Debug, Clone)]
pub struct DiscoveredPeer {
    pub device_id: String,
    pub name: String,
    pub os: DeviceOs,
    pub role: DeviceRole,
    pub ip: String,
    pub lan_port: u16,
    pub last_seen: std::time::Instant,
}

#[derive(Debug, Clone)]
pub enum LanInboundKind {
    Connected {
        peer_id: String,
        peer_name: String,
        peer_os: DeviceOs,
        peer_role: DeviceRole,
        screen_w: u32,
        screen_h: u32,
    },
    Disconnected,
    HostUnpaired,
    Enter {
        from_edge: ScreenEdge,
        pos_norm: f32,
    },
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
    Clipboard(ClipboardContent),
    EdgeReturn {
        edge: ScreenEdge,
        pos_norm: Option<f32>,
    },
    RelayToTarget {
        target_id: String,
        inner: Box<LanPacket>,
    },
}

#[derive(Debug, Clone)]
pub struct LanInboundEvent {
    pub peer_host: String,
    pub peer_id: String,
    pub kind: LanInboundKind,
}

pub struct LanServiceHandle {
    pub port: u16,
    local_info: Arc<Mutex<LocalIdentity>>,
    settings: Arc<Mutex<AppSettings>>,
    peer_statuses: Arc<Mutex<BTreeMap<String, LanPeerStatus>>>,
    peer_senders: Arc<Mutex<BTreeMap<String, mpsc::UnboundedSender<LanPacket>>>>,
    host_to_sender: Arc<Mutex<BTreeMap<String, mpsc::UnboundedSender<LanPacket>>>>,
    active_sessions: Arc<Mutex<Vec<ActiveSession>>>,
    discovered_peers: Arc<Mutex<BTreeMap<String, DiscoveredPeer>>>,
    lan_diag: Arc<Mutex<String>>,
    stop: Arc<AtomicBool>,
    rt: tokio::runtime::Handle,
    clip_drop_dir: PathBuf,
}

#[derive(Debug, Clone)]
pub struct LocalIdentity {
    pub device_id: String,
    pub name: String,
    pub os: DeviceOs,
    pub role: DeviceRole,
    pub screen_w: u32,
    pub screen_h: u32,
}

impl LanServiceHandle {
    pub fn peer_statuses(&self) -> Vec<LanPeerStatus> {
        self.peer_statuses
            .lock()
            .unwrap()
            .values()
            .cloned()
            .collect()
    }

    pub fn discovered_peers(&self) -> Vec<DiscoveredPeer> {
        let now = std::time::Instant::now();
        let mut guard = self.discovered_peers.lock().unwrap();
        guard.retain(|_, p| now.duration_since(p.last_seen).as_secs() <= 8);
        guard.values().cloned().collect()
    }

    pub fn lan_diagnostic(&self) -> String {
        self.lan_diag.lock().unwrap().clone()
    }

    pub fn connected_count(&self) -> usize {
        self.peer_statuses
            .lock()
            .unwrap()
            .values()
            .filter(|s| s.connected)
            .count()
    }

    pub fn is_peer_connected(&self, device_id: &str) -> bool {
        if self.peer_senders.lock().unwrap().contains_key(device_id) {
            return true;
        }
        let s = self.settings.lock().unwrap();
        if let Some(dev) = s.topology.find(device_id) {
            if let DeviceTransport::LanPeer { host, .. } = &dev.transport {
                return self.host_to_sender.lock().unwrap().contains_key(host);
            }
        }
        false
    }

    pub fn update_settings(&self, settings: AppSettings) {
        self.local_info.lock().unwrap().role = settings.role;
        *self.settings.lock().unwrap() = settings.clone();
        self.cancel_mismatched_sessions(&settings);
    }

    pub fn force_reconnect(&self) {
        let guard = self.active_sessions.lock().unwrap();
        for sess in guard.iter() {
            sess.cancel.notify_waiters();
        }
        *self.lan_diag.lock().unwrap() = "Reconnecting over selected network interface...".into();
    }

    fn cancel_mismatched_sessions(&self, settings: &AppSettings) {
        let guard = self.active_sessions.lock().unwrap();
        for sess in guard.iter() {
            let mut keep = is_connection_allowed(settings, &sess.local_ip, &sess.peer_host);
            if keep && settings.role == DeviceRole::Server {
                keep = settings.topology.devices.iter().any(|d| {
                    d.id == sess.key_id
                        || matches!(&d.transport, DeviceTransport::LanPeer { host, .. } if strip_port(host) == sess.peer_host)
                });
            }
            if !keep {
                sess.cancel.notify_waiters();
            }
        }
    }

    pub fn update_local_role(&self, role: DeviceRole) {
        self.local_info.lock().unwrap().role = role;
    }

    /// Broadcasts `HostUnpaired` to every connected client and drops all active LAN sessions
    /// so paired devices unlock role selection cleanly.
    pub fn disconnect_and_unpair_all(&self) {
        self.local_info.lock().unwrap().role = DeviceRole::Unselected;
        let txs: Vec<mpsc::UnboundedSender<LanPacket>> = {
            let mut ps = self.peer_senders.lock().unwrap();
            let mut hs = self.host_to_sender.lock().unwrap();
            let mut list: Vec<_> = ps.values().cloned().collect();
            for tx in hs.values() {
                list.push(tx.clone());
            }
            ps.clear();
            hs.clear();
            list
        };
        let cancels: Vec<Arc<Notify>> = self
            .active_sessions
            .lock()
            .unwrap()
            .iter()
            .map(|s| Arc::clone(&s.cancel))
            .collect();
        for st in self.peer_statuses.lock().unwrap().values_mut() {
            st.connected = false;
            st.last_status = "Unpaired by host".into();
        }
        self.rt.spawn(async move {
            for tx in &txs {
                let _ = tx.send(LanPacket::HostUnpaired);
            }
            tokio::time::sleep(std::time::Duration::from_millis(120)).await;
            drop(txs);
            for c in cancels {
                c.notify_waiters();
            }
        });
    }

    pub fn update_local_screen(&self, w: u32, h: u32) {
        let mut info = self.local_info.lock().unwrap();
        info.screen_w = w;
        info.screen_h = h;
    }

    /// Finds a connected LAN peer matching the requested OS (used to relay to Windows BLE hub).
    pub fn find_connected_peer_by_os(&self, os: DeviceOs) -> Option<String> {
        let statuses = self.peer_statuses.lock().unwrap();
        let senders = self.peer_senders.lock().unwrap();
        for (id, st) in statuses.iter() {
            if st.connected && st.peer_os == Some(os) && senders.contains_key(id) {
                return Some(id.clone());
            }
        }
        None
    }

    /// Sends an input/control packet to the target peer by topology device ID (or configured host).
    pub fn send_to_device(&self, device_id: &str, pkt: LanPacket) -> bool {
        if let Some(tx) = self.peer_senders.lock().unwrap().get(device_id) {
            return tx.send(pkt).is_ok();
        }
        let host = {
            let s = self.settings.lock().unwrap();
            s.topology.find(device_id).and_then(|d| match &d.transport {
                DeviceTransport::LanPeer { host, .. } => Some(host.clone()),
                _ => None,
            })
        };
        if let Some(h) = host {
            if let Some(tx) = self.host_to_sender.lock().unwrap().get(&h) {
                return tx.send(pkt).is_ok();
            }
        }
        false
    }

    /// Broadcasts local clipboard (text, PNG image, or copied files) to every connected peer PC.
    pub fn broadcast_clipboard(&self, seq: u64, content: ClipboardContent) {
        let mut targets: Vec<mpsc::UnboundedSender<LanPacket>> = self
            .peer_senders
            .lock()
            .unwrap()
            .values()
            .cloned()
            .collect();
        if targets.is_empty() {
            targets = self
                .host_to_sender
                .lock()
                .unwrap()
                .values()
                .cloned()
                .collect();
        }
        if targets.is_empty() {
            return;
        }
        match content {
            ClipboardContent::Text(text) => {
                let pkt = LanPacket::ClipboardText { seq, text };
                for tx in targets {
                    let _ = tx.send(pkt.clone());
                }
            }
            ClipboardContent::Png(png_bytes) => {
                let pkt = LanPacket::ClipboardPng { seq, png_bytes };
                for tx in targets {
                    let _ = tx.send(pkt.clone());
                }
            }
            ClipboardContent::Files(paths) => {
                let transfer_id = NEXT_TRANSFER_ID.fetch_add(1, Ordering::Relaxed);
                self.rt.spawn(async move {
                    let mut metas = Vec::new();
                    let mut valid_paths = Vec::new();
                    for p in paths {
                        if let Ok(meta) = fs::metadata(&p) {
                            if meta.is_file() {
                                let name = p
                                    .file_name()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("file.bin")
                                    .to_string();
                                metas.push(LanFileMeta {
                                    name,
                                    size: meta.len(),
                                });
                                valid_paths.push(p);
                            }
                        }
                    }
                    if metas.is_empty() {
                        return;
                    }
                    let start_pkt = LanPacket::ClipboardFilesStart {
                        seq,
                        transfer_id,
                        files: metas,
                    };
                    for tx in &targets {
                        let _ = tx.send(start_pkt.clone());
                    }
                    for (idx, path) in valid_paths.into_iter().enumerate() {
                        if let Ok(mut f) = File::open(&path) {
                            let mut offset = 0u64;
                            let mut buf = vec![0u8; FILE_CHUNK_BYTES];
                            loop {
                                match f.read(&mut buf) {
                                    Ok(0) => break,
                                    Ok(n) => {
                                        let pkt = LanPacket::FileChunk {
                                            transfer_id,
                                            file_index: idx as u32,
                                            offset,
                                            data: buf[..n].to_vec(),
                                        };
                                        for tx in &targets {
                                            let _ = tx.send(pkt.clone());
                                        }
                                        offset += n as u64;
                                    }
                                    Err(_) => break,
                                }
                            }
                        }
                    }
                    let ready_pkt = LanPacket::ClipboardFilesReady { seq, transfer_id };
                    for tx in &targets {
                        let _ = tx.send(ready_pkt.clone());
                    }
                });
            }
        }
    }

    pub fn clip_drop_dir(&self) -> &std::path::Path {
        &self.clip_drop_dir
    }

    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn make_nonce(dir_byte: u8, counter: u64) -> [u8; 12] {
    let mut n = [0u8; 12];
    n[0] = dir_byte;
    n[4..12].copy_from_slice(&counter.to_le_bytes());
    n
}

fn derive_session_key(
    shared: &[u8; 32],
    client_nonce: &[u8; 16],
    server_nonce: &[u8; 16],
    pin: &str,
) -> ([u8; 32], [u8; 32]) {
    let mut h = Sha256::new();
    h.update(b"EEAAO-LAN-v1");
    h.update(shared);
    h.update(client_nonce);
    h.update(server_nonce);
    h.update(pin.as_bytes());
    let key: [u8; 32] = h.finalize().into();

    let mut hv = Sha256::new();
    hv.update(&key);
    hv.update(b"verify");
    let proof: [u8; 32] = hv.finalize().into();
    (key, proof)
}

async fn write_raw_frame(w: &mut OwnedWriteHalf, data: &[u8]) -> io::Result<()> {
    let len = (data.len() as u32).to_be_bytes();
    w.write_all(&len).await?;
    w.write_all(data).await?;
    Ok(())
}

async fn read_raw_frame(r: &mut OwnedReadHalf) -> io::Result<Vec<u8>> {
    let mut len_buf = [0u8; 4];
    r.read_exact(&mut len_buf).await?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len == 0 || len > MAX_FRAME_LEN {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Bad frame size"));
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf).await?;
    Ok(buf)
}

async fn send_encrypted_packet(
    w: &mut OwnedWriteHalf,
    cipher: &ChaCha20Poly1305,
    dir_byte: u8,
    counter: &mut u64,
    pkt: &LanPacket,
) -> io::Result<()> {
    let plain = serde_json::to_vec(pkt).map_err(io::Error::other)?;
    let n = make_nonce(dir_byte, *counter);
    *counter += 1;
    let ct = cipher
        .encrypt(Nonce::from_slice(&n), plain.as_slice())
        .map_err(|_| io::Error::other("Encrypt failed"))?;
    write_raw_frame(w, &ct).await
}

async fn recv_encrypted_packet(
    r: &mut OwnedReadHalf,
    cipher: &ChaCha20Poly1305,
    dir_byte: u8,
    counter: &mut u64,
) -> io::Result<LanPacket> {
    let ct = read_raw_frame(r).await?;
    let n = make_nonce(dir_byte, *counter);
    *counter += 1;
    let plain = cipher
        .decrypt(Nonce::from_slice(&n), ct.as_slice())
        .map_err(|_| io::Error::new(io::ErrorKind::PermissionDenied, "Auth/PIN mismatch"))?;
    serde_json::from_slice(&plain).map_err(io::Error::other)
}

struct PendingFileTransfer {
    dir: PathBuf,
    files: Vec<PathBuf>,
}

fn strip_port(raw: &str) -> &str {
    let s = raw.trim();
    if let Some((h, p)) = s.rsplit_once(':') {
        if p.parse::<u16>().is_ok() {
            return h.trim();
        }
    }
    s
}

fn is_connection_allowed(settings: &AppSettings, local_sock_ip: &str, peer_host: &str) -> bool {
    let pref_local = strip_port(&settings.preferred_local_ip);
    if !pref_local.is_empty() && !local_sock_ip.is_empty() && local_sock_ip != pref_local {
        return false;
    }
    if settings.role == DeviceRole::Client {
        let want_srv = strip_port(&settings.client_server_ip);
        if !want_srv.is_empty() && peer_host != want_srv {
            return false;
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
async fn run_encrypted_session(
    stream: TcpStream,
    peer_host: String,
    is_client: bool,
    configured_device_id: Option<String>,
    local_info: Arc<Mutex<LocalIdentity>>,
    settings: Arc<Mutex<AppSettings>>,
    peer_statuses: Arc<Mutex<BTreeMap<String, LanPeerStatus>>>,
    peer_senders: Arc<Mutex<BTreeMap<String, mpsc::UnboundedSender<LanPacket>>>>,
    host_to_sender: Arc<Mutex<BTreeMap<String, mpsc::UnboundedSender<LanPacket>>>>,
    active_sessions: Arc<Mutex<Vec<ActiveSession>>>,
    diag: Arc<Mutex<String>>,
    inbound_tx: mpsc::UnboundedSender<LanInboundEvent>,
    clip_drop_dir: PathBuf,
    stop: Arc<AtomicBool>,
) {
    let local_sock_ip = stream
        .local_addr()
        .map(|sa| sa.ip().to_string())
        .unwrap_or_default();
    let allowed_initial = {
        let s = settings.lock().unwrap();
        is_connection_allowed(&s, &local_sock_ip, &peer_host)
    };
    if !allowed_initial {
        return;
    }
    let _ = stream.set_nodelay(true);
    let (mut r, mut w) = stream.into_split();

    let (local_id, local_name, local_os, local_role, sw, sh, pin) = {
        let li = local_info.lock().unwrap();
        let pin = settings.lock().unwrap().pin.clone();
        (
            li.device_id.clone(),
            li.name.clone(),
            li.os,
            li.role,
            li.screen_w,
            li.screen_h,
            pin,
        )
    };

    let secret = EphemeralSecret::random_from_rng(OsRng);
    let pubkey = PublicKey::from(&secret).to_bytes();
    let mut nonce = [0u8; 16];
    OsRng.fill_bytes(&mut nonce);

    let init = HandshakeInit {
        protocol_ver: LAN_PROTOCOL_VERSION,
        device_id: local_id.clone(),
        name: local_name.clone(),
        os: local_os,
        role: local_role,
        screen_w: sw,
        screen_h: sh,
        nonce,
        pubkey,
    };
    let Ok(init_bytes) = serde_json::to_vec(&init) else {
        return;
    };
    if write_raw_frame(&mut w, &init_bytes).await.is_err() {
        return;
    }
    let Ok(peer_init_bytes) = read_raw_frame(&mut r).await else {
        return;
    };
    let Ok(peer_init) = serde_json::from_slice::<HandshakeInit>(&peer_init_bytes) else {
        return;
    };
    if peer_init.protocol_ver != LAN_PROTOCOL_VERSION {
        *diag.lock().unwrap() = format!(
            "Version mismatch with {peer_host} (update EEAAO on both PCs)"
        );
        return;
    }

    let peer_pub = PublicKey::from(peer_init.pubkey);
    let shared = secret.diffie_hellman(&peer_pub);
    let (client_n, server_n) = if is_client {
        (&nonce, &peer_init.nonce)
    } else {
        (&peer_init.nonce, &nonce)
    };
    let (key, expected_proof) = derive_session_key(shared.as_bytes(), client_n, server_n, &pin);
    let cipher = ChaCha20Poly1305::new_from_slice(&key).expect("32-byte key");

    let tx_dir = if is_client { 0x01 } else { 0x02 };
    let rx_dir = if is_client { 0x02 } else { 0x01 };
    let mut tx_cnt = 1u64;
    let mut rx_cnt = 1u64;

    let auth_pkt = LanPacket::AuthVerify {
        device_id: local_id.clone(),
        name: local_name,
        os: local_os,
        role: local_role,
        screen_w: sw,
        screen_h: sh,
        proof: expected_proof,
    };
    if send_encrypted_packet(&mut w, &cipher, tx_dir, &mut tx_cnt, &auth_pkt)
        .await
        .is_err()
    {
        return;
    }

    let Ok(LanPacket::AuthVerify {
        device_id: remote_dev_id,
        name: peer_name,
        os: peer_os,
        role: peer_role,
        screen_w: pw,
        screen_h: ph,
        proof: peer_proof,
    }) = recv_encrypted_packet(&mut r, &cipher, rx_dir, &mut rx_cnt).await
    else {
        *diag.lock().unwrap() = format!("Wrong PIN or handshake rejected by {peer_host}");
        if let Some(id) = configured_device_id.as_ref() {
            if let Some(st) = peer_statuses.lock().unwrap().get_mut(id) {
                st.connected = false;
                st.last_status = "Wrong PIN or handshake rejected".into();
            }
        }
        return;
    };

    if peer_proof != expected_proof {
        *diag.lock().unwrap() = format!("PIN verification failed with {peer_host}");
        return;
    }
    let allowed_now = {
        let s = settings.lock().unwrap();
        is_connection_allowed(&s, &local_sock_ip, &peer_host)
    };
    if !allowed_now {
        return;
    }
    *diag.lock().unwrap() = format!("Connected to {peer_name} ({peer_host})");

    let key_id = configured_device_id.unwrap_or_else(|| {
        let s = settings.lock().unwrap();
        if s.topology.find(&remote_dev_id).is_some() {
            return remote_dev_id.clone();
        }
        if let Some(d) = s.topology.devices.iter().find(|d| {
            matches!(&d.transport, DeviceTransport::LanPeer { host, .. } if strip_port(host) == peer_host)
        }) {
            return d.id.clone();
        }
        let os_matches: Vec<&str> = s
            .topology
            .devices
            .iter()
            .filter(|d| {
                matches!(&d.transport, DeviceTransport::LanPeer { .. }) && d.os == peer_os
            })
            .map(|d| d.id.as_str())
            .collect();
        if os_matches.len() == 1 {
            return os_matches[0].to_string();
        }
        remote_dev_id.clone()
    });

    let sess_id = NEXT_SESSION_ID.fetch_add(1, Ordering::Relaxed);
    let cancel = Arc::new(Notify::new());
    {
        let mut sessions = active_sessions.lock().unwrap();
        for old in sessions.iter() {
            if old.key_id == key_id || old.peer_host == peer_host {
                old.cancel.notify_waiters();
            }
        }
        sessions.push(ActiveSession {
            id: sess_id,
            key_id: key_id.clone(),
            local_ip: local_sock_ip.clone(),
            peer_host: peer_host.clone(),
            cancel: Arc::clone(&cancel),
        });
    }

    let (pkt_tx, mut pkt_rx) = mpsc::unbounded_channel::<LanPacket>();
    peer_senders
        .lock()
        .unwrap()
        .insert(key_id.clone(), pkt_tx.clone());
    host_to_sender
        .lock()
        .unwrap()
        .insert(peer_host.clone(), pkt_tx.clone());

    let current_port = settings.lock().unwrap().lan_port;
    peer_statuses.lock().unwrap().insert(
        key_id.clone(),
        LanPeerStatus {
            host: peer_host.clone(),
            port: current_port,
            connected: true,
            peer_name: peer_name.clone(),
            peer_os: Some(peer_os),
            peer_role: Some(peer_role),
            screen_w: pw,
            screen_h: ph,
            last_status: format!("Encrypted ({} via {peer_host})", peer_os.label()),
        },
    );

    let _ = inbound_tx.send(LanInboundEvent {
        peer_host: peer_host.clone(),
        peer_id: key_id.clone(),
        kind: LanInboundKind::Connected {
            peer_id: remote_dev_id,
            peer_name,
            peer_os,
            peer_role,
            screen_w: pw,
            screen_h: ph,
        },
    });

    let write_cipher = cipher.clone();
    let stop_w = Arc::clone(&stop);
    let cancel_w = Arc::clone(&cancel);
    let writer_task = tokio::spawn(async move {
        let mut ping_tick = tokio::time::interval(std::time::Duration::from_millis(2500));
        let mut queued_pkt: Option<LanPacket> = None;
        loop {
            if stop_w.load(Ordering::SeqCst) {
                break;
            }
            let mut pkt = if let Some(p) = queued_pkt.take() {
                p
            } else {
                tokio::select! {
                    _ = cancel_w.notified() => break,
                    _ = ping_tick.tick() => LanPacket::Ping(0),
                    maybe_pkt = pkt_rx.recv() => {
                        let Some(p) = maybe_pkt else { break; };
                        p
                    }
                }
            };
            if let LanPacket::MouseRel { mut dx, mut dy } = pkt {
                while let Ok(nxt) = pkt_rx.try_recv() {
                    if let LanPacket::MouseRel { dx: d2x, dy: d2y } = nxt {
                        dx += d2x;
                        dy += d2y;
                    } else {
                        queued_pkt = Some(nxt);
                        break;
                    }
                }
                pkt = LanPacket::MouseRel { dx, dy };
            }
            if send_encrypted_packet(&mut w, &write_cipher, tx_dir, &mut tx_cnt, &pkt)
                .await
                .is_err()
            {
                break;
            }
        }
    });

    let mut active_transfers: BTreeMap<u64, PendingFileTransfer> = BTreeMap::new();
    while !stop.load(Ordering::SeqCst) {
        let recv_res = tokio::select! {
            _ = cancel.notified() => break,
            _ = async {
                while !stop.load(Ordering::SeqCst) {
                    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                }
            } => break,
            res = tokio::time::timeout(
                std::time::Duration::from_secs(8),
                recv_encrypted_packet(&mut r, &cipher, rx_dir, &mut rx_cnt),
            ) => match res {
                Ok(inner) => inner,
                Err(_) => break,
            }
        };
        let Ok(pkt) = recv_res else {
            break;
        };
        let kind = match pkt {
            LanPacket::AuthVerify { .. } => continue,
            LanPacket::Ping(ts) => {
                let _ = pkt_tx.send(LanPacket::Pong(ts));
                continue;
            }
            LanPacket::Pong(_) => continue,
            LanPacket::Enter {
                from_edge,
                pos_norm,
            } => LanInboundKind::Enter {
                from_edge,
                pos_norm,
            },
            LanPacket::Leave => LanInboundKind::Leave,
            LanPacket::MouseRel { dx, dy } => LanInboundKind::MouseRel { dx, dy },
            LanPacket::MouseButton { button, down } => LanInboundKind::MouseButton { button, down },
            LanPacket::MouseScroll { dx, dy } => LanInboundKind::MouseScroll { dx, dy },
            LanPacket::Key {
                source_os,
                hid_usage,
                hid_mods,
                down,
            } => LanInboundKind::Key {
                source_os,
                hid_usage,
                hid_mods,
                down,
            },
            LanPacket::Consumer { bit, down } => LanInboundKind::Consumer { bit, down },
            LanPacket::ClipboardText { text, .. } => {
                LanInboundKind::Clipboard(ClipboardContent::Text(text))
            }
            LanPacket::ClipboardPng { png_bytes, .. } => {
                LanInboundKind::Clipboard(ClipboardContent::Png(png_bytes))
            }
            LanPacket::ClipboardFilesStart {
                transfer_id, files, ..
            } => {
                let dir = clip_drop_dir.join(format!("t_{transfer_id}"));
                let _ = fs::create_dir_all(&dir);
                let mut paths = Vec::new();
                for fmeta in files {
                    let safe = sanitize_clip_filename(&fmeta.name);
                    let dest = dir.join(safe);
                    if let Ok(file) = File::create(&dest) {
                        let _ = file.set_len(fmeta.size);
                    }
                    paths.push(dest);
                }
                active_transfers.insert(transfer_id, PendingFileTransfer { dir, files: paths });
                continue;
            }
            LanPacket::FileChunk {
                transfer_id,
                file_index,
                offset,
                data,
            } => {
                if let Some(tr) = active_transfers.get(&transfer_id) {
                    if let Some(path) = tr.files.get(file_index as usize) {
                        if let Ok(mut file) = OpenOptions::new().write(true).open(path) {
                            let _ = file.seek(SeekFrom::Start(offset));
                            let _ = file.write_all(&data);
                        }
                    }
                }
                continue;
            }
            LanPacket::ClipboardFilesReady { transfer_id, .. } => {
                if let Some(tr) = active_transfers.remove(&transfer_id) {
                    let _ = &tr.dir;
                    LanInboundKind::Clipboard(ClipboardContent::Files(tr.files))
                } else {
                    continue;
                }
            }
            LanPacket::EdgeReturn { edge, pos_norm } => {
                LanInboundKind::EdgeReturn { edge, pos_norm }
            }
            LanPacket::ActiveEdges(mask) => LanInboundKind::ActiveEdges(mask),
            LanPacket::RelayToTarget { target_id, inner } => {
                LanInboundKind::RelayToTarget { target_id, inner }
            }
            LanPacket::HostUnpaired => {
                let _ = inbound_tx.send(LanInboundEvent {
                    peer_host: peer_host.clone(),
                    peer_id: key_id.clone(),
                    kind: LanInboundKind::HostUnpaired,
                });
                break;
            }
        };

        let _ = inbound_tx.send(LanInboundEvent {
            peer_host: peer_host.clone(),
            peer_id: key_id.clone(),
            kind,
        });
    }

    writer_task.abort();
    active_sessions.lock().unwrap().retain(|s| s.id != sess_id);
    let mut removed_key = false;
    {
        let mut ps = peer_senders.lock().unwrap();
        if ps.get(&key_id).is_some_and(|tx| tx.same_channel(&pkt_tx)) {
            ps.remove(&key_id);
            removed_key = true;
        }
    }
    {
        let mut hs = host_to_sender.lock().unwrap();
        if hs.get(&peer_host).is_some_and(|tx| tx.same_channel(&pkt_tx)) {
            hs.remove(&peer_host);
        }
    }
    if removed_key {
        if let Some(st) = peer_statuses.lock().unwrap().get_mut(&key_id) {
            st.connected = false;
            st.last_status = "Disconnected".into();
        }
        let _ = inbound_tx.send(LanInboundEvent {
            peer_host,
            peer_id: key_id,
            kind: LanInboundKind::Disconnected,
        });
    }
}

fn default_gateway_local_ipv4() -> Option<Ipv4Addr> {
    if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("8.8.8.8:80").is_ok() {
            if let Ok(SocketAddr::V4(sa)) = sock.local_addr() {
                let ip = *sa.ip();
                if !ip.is_loopback() && !ip.is_unspecified() {
                    return Some(ip);
                }
            }
        }
    }
    None
}

fn is_valid_unicast_ipv4(ip: Ipv4Addr) -> bool {
    !ip.is_loopback() && !ip.is_unspecified() && !ip.is_multicast() && !ip.is_link_local()
}

#[cfg(any(target_os = "linux", test))]
fn parse_linux_fib_trie(text: &str) -> Vec<Ipv4Addr> {
    let mut addrs = Vec::new();
    let lines: Vec<&str> = text.lines().collect();
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if let Some(candidate) = trimmed.strip_prefix("|-- ") {
            if let Ok(ip) = candidate.trim().parse::<Ipv4Addr>() {
                if is_valid_unicast_ipv4(ip) {
                    let is_local_host = lines
                        .get(idx + 1)
                        .is_some_and(|next| next.contains("/32 host LOCAL"));
                    if is_local_host && !addrs.contains(&ip) {
                        addrs.push(ip);
                    }
                }
            }
        }
    }
    addrs
}

#[cfg(target_os = "windows")]
fn os_assigned_ipv4s() -> Vec<Ipv4Addr> {
    use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
    use windows::Win32::NetworkManagement::IpHelper::{GetIpAddrTable, MIB_IPADDRTABLE};

    let mut out = Vec::new();
    let mut size: u32 = 0;
    let rc1 = unsafe { GetIpAddrTable(None, &mut size, false) };
    if rc1 != ERROR_INSUFFICIENT_BUFFER.0 || size < std::mem::size_of::<MIB_IPADDRTABLE>() as u32 {
        return out;
    }
    let mut buf = vec![0u8; size as usize];
    let table_ptr = buf.as_mut_ptr() as *mut MIB_IPADDRTABLE;
    let rc2 = unsafe { GetIpAddrTable(Some(table_ptr), &mut size, false) };
    if rc2 == 0 {
        let num = unsafe { (*table_ptr).dwNumEntries as usize };
        let rows_ptr = unsafe { std::ptr::addr_of!((*table_ptr).table[0]) };
        let row_size = unsafe { std::mem::size_of_val(&(*table_ptr).table[0]) };
        let max_rows = (buf.len().saturating_sub(std::mem::size_of::<u32>())) / row_size.max(1);
        for i in 0..num.min(max_rows) {
            let row = unsafe { std::ptr::read_unaligned(rows_ptr.add(i)) };
            let ip = Ipv4Addr::from(row.dwAddr.to_ne_bytes());
            if is_valid_unicast_ipv4(ip) && !out.contains(&ip) {
                out.push(ip);
            }
        }
    }
    out
}

#[cfg(target_os = "linux")]
fn os_assigned_ipv4s() -> Vec<Ipv4Addr> {
    fs::read_to_string("/proc/net/fib_trie")
        .map(|txt| parse_linux_fib_trie(&txt))
        .unwrap_or_default()
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn os_assigned_ipv4s() -> Vec<Ipv4Addr> {
    Vec::new()
}

pub fn detect_local_interfaces() -> Vec<LocalInterface> {
    let mut ips = os_assigned_ipv4s();
    for target in [
        "10.0.0.1:80",
        "10.0.0.2:80",
        "10.0.0.254:80",
        "172.16.0.1:80",
        "192.168.1.1:80",
        "192.168.29.1:80",
        "8.8.8.8:80",
    ] {
        if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
            if sock.connect(target).is_ok() {
                if let Ok(IpAddr::V4(v4)) = sock.local_addr().map(|sa| sa.ip()) {
                    if is_valid_unicast_ipv4(v4) && !ips.contains(&v4) {
                        ips.push(v4);
                    }
                }
            }
        }
    }

    let gw_ip = default_gateway_local_ipv4();
    let mut ifaces: Vec<(u8, LocalInterface)> = ips
        .into_iter()
        .map(|ip| {
            let o = ip.octets();
            let is_10_or_172 = o[0] == 10 || (o[0] == 172 && (16..=31).contains(&o[1]));
            let is_gw = gw_ip == Some(ip);
            let (prio, is_wired_lan, tag) = if is_10_or_172 && !is_gw {
                (0u8, true, "Wired LAN")
            } else if is_10_or_172 {
                (1u8, true, "LAN / Primary")
            } else if !is_gw {
                (2u8, true, "Direct LAN")
            } else {
                (3u8, false, "Wi-Fi / Internet")
            };
            (
                prio,
                LocalInterface {
                    ip: ip.to_string(),
                    label: format!("{tag} ({ip})"),
                    is_wired_lan,
                },
            )
        })
        .collect();
    ifaces.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.ip.cmp(&b.1.ip)));
    ifaces.into_iter().map(|(_, iface)| iface).collect()
}

pub fn preferred_pc_lan_ip(preferred_local_ip: &str) -> String {
    let pref = strip_port(preferred_local_ip);
    if !pref.is_empty() {
        return pref.to_string();
    }
    detect_local_interfaces()
        .into_iter()
        .next()
        .map(|i| i.ip)
        .unwrap_or_else(|| "127.0.0.1".into())
}

fn detect_local_ipv4s() -> Vec<Ipv4Addr> {
    detect_local_interfaces()
        .into_iter()
        .filter_map(|i| i.ip.parse::<Ipv4Addr>().ok())
        .collect()
}

async fn scan_subnets_for_lan_port(
    local_ips: Vec<std::net::Ipv4Addr>,
    lan_port: u16,
    stop: Arc<AtomicBool>,
) -> Vec<String> {
    let mut candidates = Vec::new();
    for lip in local_ips {
        let o = lip.octets();
        for last in 1u8..=254 {
            if last == o[3] {
                continue;
            }
            candidates.push(format!("{}.{}.{}.{}", o[0], o[1], o[2], last));
        }
    }
    let mut found = Vec::new();
    for chunk in candidates.chunks(128) {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let mut set = tokio::task::JoinSet::new();
        for ip in chunk {
            let ip_c = ip.clone();
            set.spawn(async move {
                let addr = format!("{ip_c}:{lan_port}");
                if let Ok(Ok(stream)) = tokio::time::timeout(
                    std::time::Duration::from_millis(240),
                    TcpStream::connect(&addr),
                )
                .await
                {
                    drop(stream);
                    Some(ip_c)
                } else {
                    None
                }
            });
        }
        while let Some(res) = set.join_next().await {
            if let Ok(Some(ip)) = res {
                found.push(ip);
            }
        }
    }
    found
}

pub fn spawn_lan_service(
    rt: &tokio::runtime::Handle,
    settings: AppSettings,
    local_info: LocalIdentity,
) -> (LanServiceHandle, mpsc::UnboundedReceiver<LanInboundEvent>) {
    let port = settings.lan_port;
    let settings_arc = Arc::new(Mutex::new(settings));
    let local_arc = Arc::new(Mutex::new(local_info));
    let peer_statuses = Arc::new(Mutex::new(BTreeMap::new()));
    let peer_senders = Arc::new(Mutex::new(BTreeMap::new()));
    let host_to_sender = Arc::new(Mutex::new(BTreeMap::new()));
    let active_sessions = Arc::new(Mutex::new(Vec::new()));
    let discovered_peers = Arc::new(Mutex::new(BTreeMap::new()));
    let lan_diag = Arc::new(Mutex::new(format!("Listening on TCP port {port}")));
    let stop = Arc::new(AtomicBool::new(false));
    let clip_drop_dir = default_clip_drop_dir();
    let _ = fs::create_dir_all(&clip_drop_dir);
    let (inbound_tx, inbound_rx) = mpsc::unbounded_channel();

    // 1. Inbound TCP listener for any incoming Windows/Linux/macOS peers
    {
        let s = Arc::clone(&settings_arc);
        let l = Arc::clone(&local_arc);
        let st = Arc::clone(&peer_statuses);
        let ps = Arc::clone(&peer_senders);
        let hs = Arc::clone(&host_to_sender);
        let sess = Arc::clone(&active_sessions);
        let tx = inbound_tx.clone();
        let dir = clip_drop_dir.clone();
        let diag = Arc::clone(&lan_diag);
        let stop_l = Arc::clone(&stop);
        rt.spawn(async move {
            let listener = match TcpListener::bind(("0.0.0.0", port)).await {
                Ok(l) => l,
                Err(e) => {
                    *diag.lock().unwrap() = format!("TCP listen error on port {port}: {e}");
                    return;
                }
            };
            while !stop_l.load(Ordering::SeqCst) {
                tokio::select! {
                    _ = tokio::time::sleep(std::time::Duration::from_millis(500)) => {}
                    accepted = listener.accept() => {
                        let Ok((stream, addr)) = accepted else { break; };
                        let s2 = Arc::clone(&s);
                        let l2 = Arc::clone(&l);
                        let st2 = Arc::clone(&st);
                        let ps2 = Arc::clone(&ps);
                        let hs2 = Arc::clone(&hs);
                        let sess2 = Arc::clone(&sess);
                        let diag2 = Arc::clone(&diag);
                        let tx2 = tx.clone();
                        let dir2 = dir.clone();
                        let stop2 = Arc::clone(&stop_l);
                        tokio::spawn(async move {
                            run_encrypted_session(
                                stream,
                                addr.ip().to_string(),
                                false,
                                None,
                                l2,
                                s2,
                                st2,
                                ps2,
                                hs2,
                                sess2,
                                diag2,
                                tx2,
                                dir2,
                                stop2,
                            )
                            .await;
                        });
                    }
                }
            }
        });
    }

    // 2. UDP LAN auto-discovery beacon (finds Windows/Linux peers across Wi-Fi & Ethernet)
    {
        let s = Arc::clone(&settings_arc);
        let l = Arc::clone(&local_arc);
        let disc = Arc::clone(&discovered_peers);
        let stop_u = Arc::clone(&stop);
        rt.spawn(async move {
            let sock = match tokio::net::UdpSocket::bind(("0.0.0.0", DISCOVERY_UDP_PORT)).await {
                Ok(u) => u,
                Err(_) => match tokio::net::UdpSocket::bind("0.0.0.0:0").await {
                    Ok(u) => u,
                    Err(_) => return,
                },
            };
            let _ = sock.set_broadcast(true);
            let mut tick = tokio::time::interval(std::time::Duration::from_millis(1600));
            let mut buf = [0u8; 1024];
            loop {
                if stop_u.load(Ordering::SeqCst) {
                    break;
                }
                tokio::select! {
                    _ = tick.tick() => {
                        let (dev_id, name, os, role) = {
                            let li = l.lock().unwrap();
                            (li.device_id.clone(), li.name.clone(), li.os, li.role)
                        };
                        let pref_ip_str = {
                            let gs = s.lock().unwrap();
                            strip_port(&gs.preferred_local_ip).to_string()
                        };
                        if role != DeviceRole::Unselected {
                            let beacon = LanBeacon {
                                app: "EEAAO".into(),
                                device_id: dev_id,
                                name,
                                os,
                                role,
                                lan_port: port,
                            };
                            if let Ok(bytes) = serde_json::to_vec(&beacon) {
                                if let Ok(pref_v4) = pref_ip_str.parse::<Ipv4Addr>() {
                                    let o = pref_v4.octets();
                                    let bcast = format!("{}.{}.{}.255:{DISCOVERY_UDP_PORT}", o[0], o[1], o[2]);
                                    let _ = sock.send_to(&bytes, bcast).await;
                                } else {
                                    for ip in detect_local_ipv4s() {
                                        let o = ip.octets();
                                        let bcast = format!("{}.{}.{}.255:{DISCOVERY_UDP_PORT}", o[0], o[1], o[2]);
                                        let _ = sock.send_to(&bytes, bcast).await;
                                    }
                                    let _ = sock.send_to(&bytes, format!("255.255.255.255:{DISCOVERY_UDP_PORT}")).await;
                                }
                            }
                        }
                    }
                    recv = sock.recv_from(&mut buf) => {
                        if let Ok((n, src)) = recv {
                            if let Ok(b) = serde_json::from_slice::<LanBeacon>(&buf[..n]) {
                                if b.app == "EEAAO" {
                                    if let std::net::IpAddr::V4(v4) = src.ip() {
                                        if !v4.is_loopback() && !detect_local_ipv4s().contains(&v4) {
                                            let ip_str = v4.to_string();
                                            let key = format!("{ip_str}:{}", b.lan_port);
                                            disc.lock().unwrap().insert(key, DiscoveredPeer {
                                                device_id: b.device_id,
                                                name: b.name,
                                                os: b.os,
                                                role: b.role,
                                                ip: ip_str,
                                                lan_port: b.lan_port,
                                                last_seen: std::time::Instant::now(),
                                            });
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        });
    }

    // 3. Outbound peer connector loop: keeps connections alive for configured/discovered peers
    {
        let s = Arc::clone(&settings_arc);
        let l = Arc::clone(&local_arc);
        let st = Arc::clone(&peer_statuses);
        let ps = Arc::clone(&peer_senders);
        let hs = Arc::clone(&host_to_sender);
        let sess = Arc::clone(&active_sessions);
        let disc = Arc::clone(&discovered_peers);
        let diag = Arc::clone(&lan_diag);
        let tx = inbound_tx;
        let dir = clip_drop_dir.clone();
        let stop_c = Arc::clone(&stop);
        let rt_c = rt.clone();
        rt.spawn(async move {
            let connecting: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
            let connecting_arc = Arc::new(Mutex::new(connecting));
            let mut last_scan: Option<std::time::Instant> = None;
            loop {
                if stop_c.load(Ordering::SeqCst) {
                    break;
                }
                let (role_now, client_port, client_ip_blank, pref_local_ip, mut peers) = {
                    let guard = s.lock().unwrap();
                    let pref_local = strip_port(&guard.preferred_local_ip).to_string();
                    let list: Vec<(String, String, u16, bool)> = match guard.role {
                        DeviceRole::Server => guard
                            .topology
                            .devices
                            .iter()
                            .filter_map(|d| match &d.transport {
                                DeviceTransport::LanPeer { host, port } if !host.trim().is_empty() => {
                                    Some((d.id.clone(), strip_port(host).to_string(), *port, true))
                                }
                                _ => None,
                            })
                            .collect(),
                        DeviceRole::Client => {
                            let raw = guard.client_server_ip.trim();
                            if !raw.is_empty() {
                                if let Some((h, p)) = raw.rsplit_once(':') {
                                    if let Ok(port) = p.parse::<u16>() {
                                        vec![("host_server".into(), h.trim().to_string(), port, false)]
                                    } else {
                                        vec![("host_server".into(), raw.to_string(), guard.lan_port, false)]
                                    }
                                } else {
                                    vec![("host_server".into(), raw.to_string(), guard.lan_port, false)]
                                }
                            } else {
                                // Auto-pick one best Server IP per server device_id (prefer Wired LAN subnet)
                                let now = std::time::Instant::now();
                                let pref_prefix = pref_local
                                    .rsplit_once('.')
                                    .map(|(p, _)| format!("{p}."));
                                let dguard = disc.lock().unwrap();
                                let mut by_dev: BTreeMap<String, (u8, &DiscoveredPeer)> = BTreeMap::new();
                                for p in dguard.values() {
                                    if p.role != DeviceRole::Server
                                        || now.duration_since(p.last_seen).as_secs() > 8
                                    {
                                        continue;
                                    }
                                    let prio = if pref_prefix
                                        .as_deref()
                                        .is_some_and(|px| p.ip.starts_with(px))
                                    {
                                        0u8
                                    } else if p.ip.starts_with("10.") || p.ip.starts_with("172.") {
                                        1u8
                                    } else {
                                        2u8
                                    };
                                    let replace = by_dev
                                        .get(&p.device_id)
                                        .is_none_or(|(old_prio, _)| prio < *old_prio);
                                    if replace {
                                        by_dev.insert(p.device_id.clone(), (prio, p));
                                    }
                                }
                                by_dev
                                    .into_values()
                                    .map(|(_, p)| (format!("disc_{}", p.ip), p.ip.clone(), p.lan_port, false))
                                    .collect()
                            }
                        }
                        DeviceRole::Unselected => Vec::new(),
                    };
                    (
                        guard.role,
                        guard.lan_port,
                        guard.client_server_ip.trim().is_empty(),
                        pref_local,
                        list,
                    )
                };
                if role_now == DeviceRole::Client
                    && client_ip_blank
                    && peers.is_empty()
                    && ps.lock().unwrap().is_empty()
                    && last_scan.is_none_or(|t| t.elapsed().as_secs() >= 4)
                {
                    last_scan = Some(std::time::Instant::now());
                    let local_ips = if let Ok(v4) = pref_local_ip.parse::<Ipv4Addr>() {
                        vec![v4]
                    } else {
                        detect_local_ipv4s()
                    };
                    if !local_ips.is_empty() {
                        *diag.lock().unwrap() =
                            format!("Scanning LAN for EEAAO Server on port {client_port}...");
                        let found =
                            scan_subnets_for_lan_port(local_ips, client_port, Arc::clone(&stop_c))
                                .await;
                        for ip in found {
                            peers.push((format!("scan_{ip}"), ip, client_port, false));
                        }
                    }
                }
                for (id, host, peer_port, track_id) in peers {
                    let already_conn = ps.lock().unwrap().contains_key(&id)
                        || hs.lock().unwrap().contains_key(&host);
                    let already_busy = connecting_arc.lock().unwrap().contains(&id);
                    if already_conn || already_busy {
                        continue;
                    }
                    connecting_arc.lock().unwrap().insert(id.clone());
                    let s2 = Arc::clone(&s);
                    let l2 = Arc::clone(&l);
                    let st2 = Arc::clone(&st);
                    let ps2 = Arc::clone(&ps);
                    let hs2 = Arc::clone(&hs);
                    let sess2 = Arc::clone(&sess);
                    let diag2 = Arc::clone(&diag);
                    let tx2 = tx.clone();
                    let dir2 = dir.clone();
                    let stop2 = Arc::clone(&stop_c);
                    let busy_arc = Arc::clone(&connecting_arc);
                    let bind_ip_str = pref_local_ip.clone();
                    rt_c.spawn(async move {
                        let addr = format!("{host}:{peer_port}");
                        let connect_fut = async {
                            let target_sa: SocketAddr = addr
                                .parse()
                                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Bad IP"))?;
                            let bind_v4 = bind_ip_str.parse::<Ipv4Addr>().ok();
                            if let (Some(local_v4), SocketAddr::V4(remote_v4)) = (bind_v4, target_sa) {
                                if !remote_v4.ip().is_loopback() {
                                    let sock = TcpSocket::new_v4()?;
                                    sock.bind(SocketAddr::V4(SocketAddrV4::new(local_v4, 0)))?;
                                    return sock.connect(target_sa).await;
                                }
                            }
                            TcpStream::connect(&addr).await
                        };
                        match tokio::time::timeout(
                            std::time::Duration::from_millis(1200),
                            connect_fut,
                        )
                        .await
                        {
                            Ok(Ok(stream)) => {
                                *diag2.lock().unwrap() = format!("Connected to {addr}");
                                run_encrypted_session(
                                    stream,
                                    host,
                                    true,
                                    if track_id { Some(id.clone()) } else { None },
                                    l2,
                                    s2,
                                    st2,
                                    ps2,
                                    hs2,
                                    sess2,
                                    diag2,
                                    tx2,
                                    dir2,
                                    stop2,
                                )
                                .await;
                            }
                            Ok(Err(e)) => {
                                *diag2.lock().unwrap() =
                                    format!("Cannot reach {addr}: {e}");
                            }
                            Err(_) => {
                                *diag2.lock().unwrap() =
                                    format!("Timed out reaching {addr} (check IP or firewall)");
                            }
                        }
                        busy_arc.lock().unwrap().remove(&id);
                    });
                }
                tokio::time::sleep(std::time::Duration::from_millis(1600)).await;
            }
        });
    }

    (
        LanServiceHandle {
            port,
            local_info: local_arc,
            settings: settings_arc,
            peer_statuses,
            peer_senders,
            host_to_sender,
            active_sessions,
            discovered_peers,
            lan_diag,
            stop,
            rt: rt.clone(),
            clip_drop_dir,
        },
        inbound_rx,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use eeaao_core::DeviceNode;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn x25519_pin_handshake_and_file_copy_roundtrip() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();

        let unique = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let src_dir = std::env::temp_dir().join(format!("eeaao_lan_src_{unique}"));
        let _ = fs::create_dir_all(&src_dir);
        let test_file = src_dir.join("hello.bin");
        let payload = vec![0x5Au8; 300_000]; // 300 KB -> spans 2 chunks cleanly
        fs::write(&test_file, &payload).unwrap();

        // Pick ephemeral server port by probing TcpListener
        let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let srv_port = probe.local_addr().unwrap().port();
        drop(probe);
        let probe2 = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let cli_port = probe2.local_addr().unwrap().port();
        drop(probe2);

        let mut srv_settings = AppSettings::default();
        srv_settings.role = DeviceRole::Client;
        srv_settings.lan_port = srv_port;
        srv_settings.pin = "4829".into();
        srv_settings.topology.devices = vec![DeviceNode {
            id: "linux".into(),
            name: "Linux Test".into(),
            os: DeviceOs::Linux,
            transport: DeviceTransport::LocalHost,
            col: 0,
            row: 0,
            width: 1366,
            height: 768,
        }];

        let mut cli_settings = AppSettings::default();
        cli_settings.role = DeviceRole::Server;
        cli_settings.lan_port = cli_port;
        cli_settings.pin = "4829".into();
        cli_settings.topology.devices = vec![
            DeviceNode {
                id: "windows".into(),
                name: "Windows Test".into(),
                os: DeviceOs::Windows,
                transport: DeviceTransport::LocalHost,
                col: 0,
                row: 0,
                width: 1920,
                height: 1080,
            },
            DeviceNode {
                id: "linux".into(),
                name: "Linux Test".into(),
                os: DeviceOs::Linux,
                transport: DeviceTransport::LanPeer {
                    host: "127.0.0.1".into(),
                    port: srv_port,
                },
                col: 1,
                row: 0,
                width: 1366,
                height: 768,
            },
        ];

        let srv_id = LocalIdentity {
            device_id: "linux".into(),
            name: "Linux Test".into(),
            os: DeviceOs::Linux,
            role: DeviceRole::Client,
            screen_w: 1366,
            screen_h: 768,
        };
        let cli_id = LocalIdentity {
            device_id: "windows".into(),
            name: "Windows Test".into(),
            os: DeviceOs::Windows,
            role: DeviceRole::Server,
            screen_w: 1920,
            screen_h: 1080,
        };

        let (srv_handle, mut srv_rx) = spawn_lan_service(rt.handle(), srv_settings, srv_id);
        let (cli_handle, _cli_rx) = spawn_lan_service(rt.handle(), cli_settings, cli_id);

        rt.block_on(async {
            for _ in 0..40 {
                if cli_handle.is_peer_connected("linux") {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            assert!(cli_handle.is_peer_connected("linux"), "Client failed to connect");

            assert!(cli_handle.send_to_device(
                "linux",
                LanPacket::ClipboardText {
                    seq: 1,
                    text: "sync ok".into()
                }
            ));
            cli_handle.broadcast_clipboard(2, ClipboardContent::Files(vec![test_file]));

            let mut got_text = false;
            let mut got_files = Vec::new();
            for _ in 0..50 {
                if let Ok(Some(ev)) =
                    tokio::time::timeout(std::time::Duration::from_millis(200), srv_rx.recv()).await
                {
                    match ev.kind {
                        LanInboundKind::Clipboard(ClipboardContent::Text(t)) => {
                            if t == "sync ok" {
                                got_text = true;
                            }
                        }
                        LanInboundKind::Clipboard(ClipboardContent::Files(paths)) => {
                            got_files = paths;
                            break;
                        }
                        _ => {}
                    }
                }
            }
            assert!(got_text);
            assert_eq!(got_files.len(), 1);
            assert_eq!(fs::read(&got_files[0]).unwrap(), payload);
        });

        cli_handle.shutdown();
        srv_handle.shutdown();
        let _ = fs::remove_dir_all(&src_dir);
    }

    #[test]
    fn client_inbound_binds_server_tile_by_os() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();

        let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let win_port = probe.local_addr().unwrap().port();
        drop(probe);
        let probe2 = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let lin_port = probe2.local_addr().unwrap().port();
        drop(probe2);

        let mut win_settings = AppSettings::default();
        win_settings.role = DeviceRole::Server;
        win_settings.lan_port = win_port;
        win_settings.pin = "4829".into();
        win_settings.topology.devices = vec![
            DeviceNode {
                id: "windows".into(),
                name: "Windows PC".into(),
                os: DeviceOs::Windows,
                transport: DeviceTransport::LocalHost,
                col: 0,
                row: 0,
                width: 1920,
                height: 1080,
            },
            DeviceNode {
                id: "peer_3".into(),
                name: "Extra PC".into(),
                os: DeviceOs::Linux,
                transport: DeviceTransport::LanPeer {
                    host: "192.168.1.51".into(),
                    port: 24810,
                },
                col: 1,
                row: 0,
                width: 1366,
                height: 768,
            },
        ];

        let mut lin_settings = AppSettings::default();
        lin_settings.role = DeviceRole::Client;
        lin_settings.lan_port = lin_port;
        lin_settings.pin = "4829".into();
        lin_settings.client_server_ip = format!("127.0.0.1:{win_port}");

        let (win_handle, _win_rx) = spawn_lan_service(
            rt.handle(),
            win_settings,
            LocalIdentity {
                device_id: "windows".into(),
                name: "Windows PC".into(),
                os: DeviceOs::Windows,
                role: DeviceRole::Server,
                screen_w: 1920,
                screen_h: 1080,
            },
        );
        let (lin_handle, _lin_rx) = spawn_lan_service(
            rt.handle(),
            lin_settings,
            LocalIdentity {
                device_id: "linux".into(),
                name: "Linux Mint".into(),
                os: DeviceOs::Linux,
                role: DeviceRole::Client,
                screen_w: 1366,
                screen_h: 768,
            },
        );

        rt.block_on(async {
            for _ in 0..40 {
                if win_handle.is_peer_connected("peer_3") {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            assert!(
                win_handle.is_peer_connected("peer_3"),
                "Inbound Linux Client did not bind to Server tile peer_3"
            );
        });

        lin_handle.shutdown();
        win_handle.shutdown();
    }

    #[test]
    fn parses_linux_fib_trie_local_ips() {
        let sample = "\
Main:
  +-- 10.0.0.0/24 2 0 0
     |-- 10.0.0.2
        /32 host LOCAL
     |-- 10.0.0.255
        /32 link BROADCAST
  +-- 127.0.0.0/8 2 0 0
     |-- 127.0.0.1
        /32 host LOCAL
  +-- 192.168.29.0/24 2 0 0
     |-- 192.168.29.105
        /32 host LOCAL
";
        let ips = parse_linux_fib_trie(sample);
        assert_eq!(
            ips,
            vec![
                Ipv4Addr::new(10, 0, 0, 2),
                Ipv4Addr::new(192, 168, 29, 105)
            ]
        );
    }

    #[test]
    fn strict_ip_filter_rejects_unselected_interface_and_server() {
        let mut s = AppSettings::default();
        s.role = DeviceRole::Client;
        s.client_server_ip = "10.0.0.1:24810".into();
        s.preferred_local_ip = "10.0.0.2".into();

        assert!(is_connection_allowed(&s, "10.0.0.2", "10.0.0.1"));
        assert!(!is_connection_allowed(&s, "10.0.0.2", "192.168.29.206"));
        assert!(!is_connection_allowed(&s, "192.168.29.105", "10.0.0.1"));

        s.role = DeviceRole::Server;
        assert!(is_connection_allowed(&s, "10.0.0.2", "192.168.29.50"));
        assert!(!is_connection_allowed(&s, "192.168.29.206", "10.0.0.2"));
    }
}
