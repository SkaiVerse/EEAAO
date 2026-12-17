# EEAAO — Engineering & Operations Handover

**Project Root:** `D:\Softwares\Inputleap\EEAAO`  
**Current Version:** `v0.4.4` (`LAN_PROTOCOL_VERSION = 2`, `CURRENT_CONFIG_VERSION = 3`)  
**Snapshot Date:** `2026-12-17`  
**Related Docs:**
- Architecture & Milestone Plan: [implementation_plan.md](file:///<redacted>/.gemini/antigravity/brain/b99d604c-90be-4f71-82e9-660fbda0c9fa/implementation_plan.md)
- Latest Release Notes & User Steps: [walkthrough.md](file:///<redacted>/.gemini/antigravity/brain/b99d604c-90be-4f71-82e9-660fbda0c9fa/walkthrough.md)

---

## 1. Purpose & System Scope

**EEAAO** is a unified Rust desktop application replacing three separate utilities with a single tray/GUI app:
1. **iPadOS Control over Bluetooth LE HID (`0x1812`)** from Windows (and relayed from Linux through Windows): keyboard, relative mouse + horizontal AC Pan scroll, consumer media/volume controls (`0x0C`), and Windows clipboard Type-Paste (`Ctrl+Shift+V` / Smart Auto-Paste). Requires no companion app on the iPad.
2. **Encrypted Multi-PC LAN KVM (`TCP 24810` + `UDP 24811` discovery):** Low-latency cursor, keyboard, scroll, volume/media, bidirectional automatic clipboard sync (text, PNG images, and explorer/file-manager `Ctrl+C` -> `Ctrl+V` file transfers), and 2D wrap-around screen edge looping across Windows and Linux Mint (X11).
3. **PIN-Protected Wi-Fi Web & Shortcut Hub (`HTTP 8765`):** Embedded HTML5/JS web UI + QR code + `/api/raw` Apple Shortcuts endpoint + `/api/files/*` file sharing server backed by `%USERPROFILE%\Downloads\EEAAO` (or `$HOME/Downloads/EEAAO`).

Legacy sibling folders in `D:\Softwares\Inputleap\` (`Sorien`, `Sorin-Custom`, `barrier`, `DeskFlow`, `inputleap`) were kept untouched. Note that the IDE workspace was originally opened at `D:\Softwares\Inputleap\Sorien`, while all EEAAO code and builds live in `D:\Softwares\Inputleap\EEAAO`.

---

## 2. Repository Layout & Inventory

Workspace manifest: [Cargo.toml](file:///D:/Softwares/Inputleap/EEAAO/Cargo.toml) (`edition = "2024"`, `resolver = "2"`, workspace version `0.4.4`). No `.git` repository is initialized in `D:\Softwares\Inputleap\EEAAO`.

| Component | Path | Lines | Purpose |
| :--- | :--- | ---: | :--- |
| Root manifest | [Cargo.toml](file:///D:/Softwares/Inputleap/EEAAO/Cargo.toml) | 62 | Workspace deps (`eframe 0.37`, `tokio 1`, `windows 0.62`, `chacha20poly1305 0.10`, `x25519-dalek 2`, `x11rb 0.13`, `arboard 3`, `tray-icon 0.27`) |
| Linux installer script | [build-linux.sh](file:///D:/Softwares/Inputleap/EEAAO/build-linux.sh) | 44 | Installs `rustup` if missing, builds `--release`, installs `~/.local/bin/EEAAO`, icons, Desktop/menu `.desktop`, and `~/.config/autostart/eeaao.desktop` (`--background`, `X-GNOME-Autostart-Delay=5`) |
| Shared core crate | [crates/core/src/lib.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/core/src/lib.rs) | 26 | Exposes `APP_VERSION` (`env!("CARGO_PKG_VERSION")`) and core modules |
| Config & shortcuts | [crates/core/src/config.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/core/src/config.rs) | 310 | `AppSettings`, `DeviceRole`, `EdgePushLevel`, `Shortcut` / `ShortcutConfig`, load/save JSON & v1->v3 migration |
| BLE HID descriptors | [crates/core/src/hid.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/core/src/hid.rs) | 237 | `REPORT_MAP_VALUE` (Report IDs `1`, `2`, `3`), `KeyboardReport`, `MouseReport` (`build`, `coalesce`), `ConsumerReport`, `HidFrame` |
| OS keymaps | [crates/core/src/keymap.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/core/src/keymap.rs) | 361 | `DeviceOs`, `LayoutMode`, modifier remap (`Alt <-> Command`, `Win <-> Option`), VK <-> HID <-> X11 keysym tables |
| Wire protocol | [crates/core/src/proto.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/core/src/proto.rs) | 170 | `LAN_PROTOCOL_VERSION = 2`, `HandshakeInit`, `LanPacket`, `ClipboardContent`, `LanPeerStatus`, filename sanitizer |
| Screen grid & guards | [crates/core/src/topology.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/core/src/topology.rs) | 525 | `ScreenTopology`, `step_edge`, `place_device`, `VirtualScreenCursor`, `SustainedEdgeGuard`, `EscapeCounter` |
| Windows BLE GATT server | [crates/ble-win/src/lib.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/ble-win/src/lib.rs) | 644 | WinRT GATT server (`0x1812`, `0x180F`, `0x180A`), bounded `NotifyValueAsync` (`75 ms`), `MouseReport::coalesce`, paced `TypeText`/`ConsumerTap` |
| Windows input engine | [crates/input-win/src/lib.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/input-win/src/lib.rs) | 2013 | `WH_KEYBOARD_LL`, `WH_MOUSE_LL`, `WM_INPUT`, `8 ms` timer, `SendInput` guest mode, BLE relay (`RelayToTarget`), clipboard monitor |
| Windows CF_HDROP helper | [crates/input-win/src/clipfiles.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/input-win/src/clipfiles.rs) | 111 | Reads/writes `CF_HDROP` `DROPFILES` wide payloads (`pFiles = 20`) |
| Linux X11 engine | [crates/input-linux/src/lib.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/input-linux/src/lib.rs) | 1418 | `x11rb` XInput2/XTest/XFixes loop, `MotionNotify` batching, middle/right mouse swap (`2 <-> 3`), XFixes clipboard + off-thread PNG encode, `wpctl` volume |
| Linux X11 file clipboard | [crates/input-linux/src/clipfiles_x11.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/input-linux/src/clipfiles_x11.rs) | 290 | `x-special/gnome-copied-files` & `text/uri-list` read/write (Nemo/GTK compatible) |
| Encrypted LAN transport | [crates/net/src/lan.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/net/src/lan.rs) | 1695 | `spawn_lan_service`, TCP `24810`, UDP `24811`, `/24` scanner, X25519+PIN+ChaCha20-Poly1305, NIC enum/filter, session tracking, `Ping`/`Pong` |
| Wi-Fi Web & File Hub | [crates/net/src/lib.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/net/src/lib.rs) | 815 | `spawn_web_hub`, QR code helper, PIN/cookie auth, iPad clipboard HTML SPA (`navigator.clipboard` + paste listener), file upload/download |
| Desktop UI & Tray app | [crates/app/src/main.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/app/src/main.rs) | 1745 | `eframe` UI (`Choose Mode`, `Control & Loop`, `Keyboard & Volume`, `Clipboard & Files`, `Guide`), tray icon, wake server `127.0.0.1:41901`, `--background` |
| OS autostart helper | [crates/app/src/autostart.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/app/src/autostart.rs) | 239 | Windows `HKCU\...\Run\EEAAO` + legacy `Sorin` detector/remover; Linux `~/.config/autostart/eeaao.desktop` |
| Windows icon resource | [crates/app/build.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/app/build.rs) | 18 | Embeds [assets/eeaao.ico](file:///D:/Softwares/Inputleap/EEAAO/assets/eeaao.ico) & `CARGO_PKG_VERSION` via `winresource` |

### Built / Packaged Artifacts on Disk
- **Windows release executable:** [EEAAO.exe](file:///D:/Softwares/Inputleap/EEAAO/EEAAO.exe) (`17,254,912` bytes, `05-Dec-26`)
- **Linux source/installer archive:** [EEAAO-Linux-v0.4.4.zip](file:///<redacted>/Downloads/EEAAO/EEAAO-Linux-v0.4.4.zip) (`187,286` bytes, `05-Dec-26`) — bundles `Cargo.toml`, `Cargo.lock`, `build-linux.sh`, `assets/`, and `crates/` without `target/`.
- Note: `%USERPROFILE%\Downloads\EEAAO\` is also `share_folder` and currently holds unrelated user files (`Veritas Icon.png`, `Veritas-unsigned V1.ipa`, `Mislinious/`). Do not delete the folder wholesale when clean-packaging zips; only filter `EEAAO-Linux*.zip`.

---

## 3. Core Architecture & Key Engineering Solutions

### 3.1 Topology, Role Locking & Input Routing
- **Server vs Client Model ([config.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/core/src/config.rs), [main.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/app/src/main.rs)):**
  - `DeviceRole::Unselected` shows the startup chooser (`Become Server (Host)` vs `Become Client`).
  - Only `DeviceRole::Server` can drag tiles on the grid, edit edges/looping, or initiate screen switches.
  - When a `Client` pairs with a `Server`, `paired_host_id` / `paired_host_name` are saved in `settings.json`, locking out role switching on the Client until the Host clicks **Unpair All Devices & Change Role** (`LanPacket::HostUnpaired` clears Client lock and resets roles).
- **Screen Switching & Anti-Bounce ([topology.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/core/src/topology.rs)):**
  - `ScreenTopology::step_edge` resolves `(col + dx, row + dy)` or wraps across the row/column when `loop_edges == true`.
  - `edge_mask_for(id)` sends `LanPacket::ActiveEdges(mask)` to controlled guests so edge returns only trigger on edges that actually lead to another device in the Server's grid (preventing unintended exit on unconnected edges).
  - For relative-only targets like iPad BLE (`VirtualScreenCursor`), entry places the virtual cursor `140` units inside the entered edge and `SustainedEdgeGuard` requires two clamped boundary samples + sustained outward motion matching `EdgePushLevel` (`Light` / `Normal` / `Firm`) before switching.
  - Emergency exits always active while remote: **`Ctrl + Shift + Q`** or **Triple-`Esc` within `800 ms`** (`EscapeCounter`).

### 3.2 Bluetooth LE HID & Anti-Lag Pipeline (Windows -> iPadOS)
- Publishes `0x1812` HID service (encrypted Read/Notify characteristics for Report ID `1` Keyboard, `2` Mouse+Pan, `3` Consumer Media) alongside `0x180F` Battery and `0x180A` DIS ([ble-win/src/lib.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/ble-win/src/lib.rs)).
- **Lag fix (`v0.4.4`):** Fire-and-forget `NotifyValueAsync` previously flooded WinRT when `125 Hz` Windows/relay mouse events outpaced iPadOS BLE connection intervals. Now `MouseReport::coalesce` merges consecutive queued `HidFrame::Mouse` frames with identical button states (`[0]`) without touching clicks/keys, and `send_gatt_notify` awaits `NotifyValueAsync` with a `75 ms` timeout (skipping notification entirely if `SubscribedClients().Size() == 0`).
- **Linux -> iPad Relay:** Because `ble-linux` does not exist yet, when a Linux Server switches to an `ipad` tile (`DeviceTransport::BluetoothHid`), `input-linux` wraps packets inside `LanPacket::RelayToTarget { target_id: "ipad", inner }` to the connected Windows peer, which injects them into Windows `ble-win` ([input-win/src/lib.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/input-win/src/lib.rs)).

### 3.3 Encrypted LAN Protocol, Motion Coalescing & Network Selection
- **Security ([lan.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/net/src/lan.rs)):**
  - Plaintext `HandshakeInit` exchanges `protocol_ver`, identity, `16 B` nonces, and ephemeral X25519 public keys (`curve25519`).
  - Session key + `verify` proof are derived via SHA-256 over `"EEAAO-LAN-v1" || shared_secret || client_nonce || server_nonce || pin`. All subsequent frames use `ChaCha20Poly1305` with directional monotonic nonces (`tx_dir` `0x01`/`0x02`).
  - UDP beacon (`24811`) + outbound Client `/24` TCP port `24810` scanner allow auto-discovery even when Client firewall/UDP broadcast is blocked on one direction.
- **Anti-Lag (`v0.4.4`):**
  - X11 source batches `Event::MotionNotify` in `process_x11_events()`, sends coalesced `MouseRel`, and issues a single `warp_pointer(cx, cy)` + `flush()` per `8 ms` tick ([input-linux/src/lib.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/input-linux/src/lib.rs)).
  - Both `input-win` `poll_timer()` and `input-linux` `step()` coalesce consecutive inbound `MouseRel` packets before cursor injection/warp.
  - `lan.rs` `writer_task` drains and sums consecutive queued `LanPacket::MouseRel` packets before encrypting and preserves strict ordering for non-motion packets.
  - X11 clipboard monitoring only reads clipboard on `Event::XfixesSelectionNotify` (`clip_dirty`) and encodes PNG screenshots on a spawned worker thread.
- **Strict Wired LAN vs Wi-Fi Selection (`v0.4.4`):**
  - `detect_local_interfaces()` enumerates OS IPv4 adapters via Windows `GetIpAddrTable` or Linux `/proc/net/fib_trie` (+ UDP probes) and sorts `10.x` / `172.16-31.x` Wired/Direct LAN ahead of default-gateway Wi-Fi.
  - `is_connection_allowed` rejects both inbound and outbound sessions whose `local_sock_ip != preferred_local_ip` or (on Client) `peer_host != client_server_ip`.
  - Outbound `TcpSocket::bind(local_v4)` binds to `preferred_local_ip` when set, UDP beacons restrict to the selected interface's `/24` broadcast, and switching IPs calls `force_reconnect()` / `cancel_mismatched_sessions()` to abort active Wi-Fi sockets immediately.
  - Web Hub `detect_lan_ip()` intentionally continues preferring default-route / Wi-Fi IPs (`192.168.x`) because iPadOS only reaches the host over Wi-Fi, while listening on `0.0.0.0:8765`.
- **Shutdown/Reboot Resilience (`v0.4.4`):**
  - `ActiveSession` uses unique monotonic IDs + `tokio::sync::Notify` + `pkt_tx.same_channel` checks during cleanup so stale dead sessions can never overwrite newly established post-reboot sessions.
  - `writer_task` sends `LanPacket::Ping` every `2.5 s`, and the reader wraps `recv_encrypted_packet` in an `8 s` timeout so ungraceful shutdowns drop within `<= 8 s`.

### 3.4 Clipboard & File Transfer Details
- **PC <-> PC ([input-win](file:///D:/Softwares/Inputleap/EEAAO/crates/input-win/src/lib.rs), [input-linux](file:///D:/Softwares/Inputleap/EEAAO/crates/input-linux/src/lib.rs), [lan.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/net/src/lan.rs)):**
  - Supports text (`ClipboardText`), screenshots/images (`ClipboardPng`), and copied files (`ClipboardFilesStart`, `256 KiB` `FileChunk`, `ClipboardFilesReady`).
  - Staged files are saved under `default_clip_drop_dir()` (`%LOCALAPPDATA%\EEAAO\clip_drop\t_<id>` on Windows; `$XDG_CACHE_HOME/EEAAO/clip_drop/t_<id>` or `~/.cache/EEAAO/clip_drop/t_<id>` on Linux) and registered onto the target OS file clipboard (`CF_HDROP` on Windows; `x-special/gnome-copied-files` + `text/uri-list` on Linux).
- **PC <-> iPad ([net/src/lib.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/net/src/lib.rs), [input-win/src/lib.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/input-win/src/lib.rs)):**
  - PC -> iPad paste in apps: **Smart Auto-Paste** (`Ctrl+V` / `Cmd+V` when PC clipboard is fresh) or **`Ctrl+Shift+V`** runs `HidFrame::TypeText` (`1024`-char cap, ASCII mapped via `char_to_hid` over `Send` BLE HID reports with `4 ms` pacing).
  - Full-speed bidirectional text, image paste, and file transfer via iPad Safari Web Hub (`GET/POST /api/clip`, `POST /api/clip-image`, `GET/POST /api/raw`, `GET /api/files`, `/api/files/download`, `/api/files/upload` up to `512 MiB`). The web page attempts auto-read via `navigator.clipboard.readText()` on focus/visibility when permitted and auto-pushes pasted text/images.

### 3.5 Startup, Single Instance & Tray Lifecycle
- Launching with `--background` starts with `.with_visible(false)` if tray init succeeds ([main.rs](file:///D:/Softwares/Inputleap/EEAAO/crates/app/src/main.rs)).
- Window close (`X`) cancels close and hides to system tray; Quit menu / **Quit** button sets `allow_exit` and shuts down all subsystems.
- Re-opening `EEAAO.exe` sends `EEAAO_WAKE_V1\n` to `127.0.0.1:41901` (`WAKE_ADDR`) to unhide and focus the background instance.
- Calling `EeaaoApp::new` with `auto_start == true` re-applies `autostart::set_autostart(true)` so older entries automatically upgrade to include `--background` (and `X-GNOME-Autostart-Delay=5` on Linux).

---

## 4. Verification Status (Re-verified `2026-12-17`)

| Check | Outcome | Details |
| :--- | :--- | :--- |
| `cargo check --workspace --target x86_64-unknown-linux-gnu --tests` | **Passed** | `16.09s`, `0` errors, `0` warnings |
| `cargo test --workspace` | **Passed (`23 passed, 0 failed, 0 ignored`)** | `13` `eeaao_core`, `3` `eeaao_input_linux`, `1` `eeaao_input_win`, `6` `eeaao_net` (`x25519_pin_handshake_and_file_copy_roundtrip`, `client_inbound_binds_server_tile_by_os`, `parses_linux_fib_trie_local_ips`, `strict_ip_filter_rejects_unselected_interface_and_server`, Web Hub upload/download/sanitize tests) |
| Release binary `EEAAO.exe` | **Present on disk** | `17,254,912` bytes, built from `v0.4.4` on `05-Dec-26` (code unchanged since then) |
| Linux package `EEAAO-Linux-v0.4.4.zip` | **Present on disk** | `187,286` bytes in `%USERPROFILE%\Downloads\EEAAO\` |

*(Prior `v0.4.4` live tests on `05-Dec-26` also verified `--background` startup, wake listener on `41901`, `10.0.0.x:24810` `HandshakeInit` JSON response, and `8765` Web Hub listener. Runtime X11/autostart execution on the target Linux Mint laptop and hardware iPad BLE latency must still be validated physically by the user on both machines.)*

---

## 5. Live Machine State Snapshot (`2026-12-17`)

Inspected directly on the Windows development/host machine:
- **Network Adapters:** `Ethernet` = `10.0.0.x/24`; `Wi-Fi` = `192.168.x.x/24`.
- **Windows Config (`%LOCALAPPDATA%\EEAAO\settings.json`):**
  - `role`: `"Server"`, `pin`: `"<redacted>"`, `lan_port`: `24810`, `web_port`: `8765`, `auto_start`: `true`, `preferred_local_ip`: `""` (Auto).
  - 3-device row loop (`loop_edges: true`):
    - `(col 0, row 0)`: `windows` (`Windows PC (Hub)`, `1920x1080`, `LocalHost`)
    - `(col 1, row 0)`: `ipad` (`iPad`, `1210x834`, `BluetoothHid`)
    - `(col 2, row 0)`: `linux` (`Linux Mint (Hub)`, `1366x768`, `LanPeer` `10.0.0.y:24810`)
- **Windows Startup (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`):**
  - `EEAAO`: `"D:\Softwares\Inputleap\EEAAO\EEAAO.exe" --background`
  - Legacy `Sorin` entry is no longer present in `Run`.
- **Active Processes Notice:** `EEAAO.exe` was **not running** at snapshot time, while legacy **`input-leapd`** (`PID 4548`) **was running** (Windows Input Leap background service). Recommend disabling/stopping Input Leap if switching exclusively to EEAAO so both do not compete for mouse hooks or screen edges.

---

## 6. Build & Packaging Playbook

### Windows Build + Package Linux Zip (Run in PowerShell)
```powershell
cd D:\Softwares\Inputleap\EEAAO
cargo check --workspace --target x86_64-unknown-linux-gnu --tests
cargo test --workspace
cargo build --release --bin EEAAO

Stop-Process -Name EEAAO -Force -ErrorAction SilentlyContinue
Copy-Item "target\release\EEAAO.exe" "EEAAO.exe" -Force

# Update EEAAO-Linux-vX.Y.Z.zip in %USERPROFILE%\Downloads\EEAAO
Get-ChildItem "%USERPROFILE%\Downloads\EEAAO\EEAAO-Linux*.zip" -ErrorAction SilentlyContinue | Remove-Item -Force
$stage = Join-Path $env:TEMP ("eeaao_pkg_" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $stage | Out-Null
Copy-Item "Cargo.toml", "Cargo.lock", "build-linux.sh" $stage
Copy-Item "assets" (Join-Path $stage "assets") -Recurse
Copy-Item "crates" (Join-Path $stage "crates") -Recurse
Get-ChildItem $stage -Recurse -Directory -Filter "target" -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force
Add-Type -AssemblyName System.IO.Compression.FileSystem
[System.IO.Compression.ZipFile]::CreateFromDirectory($stage, "%USERPROFILE%\Downloads\EEAAO\EEAAO-Linux-v0.4.4.zip", [System.IO.Compression.CompressionLevel]::Optimal, $false)
Remove-Item $stage -Recurse -Force
```

> **Versioning Reminder:** Every new release should bump `version` in [Cargo.toml](file:///D:/Softwares/Inputleap/EEAAO/Cargo.toml), update the banner in [build-linux.sh](file:///D:/Softwares/Inputleap/EEAAO/build-linux.sh), rebuild `EEAAO.exe`, and bump the zip filename (`EEAAO-Linux-vX.Y.Z.zip`). Notice `APP_VERSION` (`0.4.4`) reads directly from `Cargo.toml` at compile time, while `LAN_PROTOCOL_VERSION` (`2`) only needs bumping if `HandshakeInit`/`LanPacket` changes wire format.

### Deploying to Linux Mint 22.3 Cinnamon (X11)
```bash
unzip -o ~/Downloads/EEAAO-Linux-v0.4.4.zip -d ~/EEAAO
cd ~/EEAAO
bash build-linux.sh
```
*(If switching Linux into **Server/Host** mode while `ufw` is active, open ports `24810/tcp`, `24811/udp`, and `8765/tcp`; in **Client** mode EEAAO scans outbound and connects without opening inbound firewall ports.)*

---

## 7. Known Gaps, Limitations & Next Backlog

1. **OS / Protocol Constraints (Unavoidable without companion iOS app):**
   - **iPad Clipboard & Paste:** iPadOS blocks third-party Bluetooth keyboards from reading/writing the system clipboard natively or sending non-ASCII Unicode effortlessly. Switching cursor back to iPad and pressing **`Ctrl+V` / `Cmd+V`** types ASCII characters up to `1024` chars via HID Type-Paste (`TypeText`), which is visibly sequential rather than OS-instant; longer text, non-ASCII, images, and `iPad -> PC` copy require the Safari Web Hub (`http://<wifi-ip>:8765/?pin=...`) or Apple Shortcuts (`/api/raw`).
   - **Windows BLE Device Name:** Windows WinRT overrides GAP `0x1800` Device Name with the PC hostname (`GattServiceProvider`), so initial iPad pairing lists the Windows PC name unless renamed on the iPad or Windows Bluetooth adapter.
2. **Current Codebase Caveats:**
   - **Linux Display Server:** [crates/input-linux](file:///D:/Softwares/Inputleap/EEAAO/crates/input-linux/src/lib.rs) targets X11 (`x11rb`) only; Wayland sessions are not supported (`PlatformEngine::Noop` on macOS, `x11rb::connect(None)` required on Linux).
   - **Dynamic Port Rebinding:** Changing `lan_port` or `web_port` persists to `settings.json`, but `TcpListener` bindings are established once at startup in `spawn_lan_service` / `spawn_web_hub` and require restarting EEAAO to take effect.
   - **`preferred_local_ip` Selection Caveat:** `EeaaoApp` passes `settings.preferred_local_ip` dynamically, and `lan.rs` filters sessions accordingly; however, `TcpListener` still binds `0.0.0.0:24810` globally (relying on `is_connection_allowed` post-accept) rather than re-binding only the selected NIC IP.
   - **`clip_drop` Cleanup:** Transferred PC <-> PC files stay under `clip_drop/t_<transfer_id>/` indefinitely until manually cleaned or reboot cache purge; no automatic TTL pruning runs yet.
   - **Git Tracking Missing:** Initializing a Git repo inside `D:\Softwares\Inputleap\EEAAO` (excluding `target/` and `EEAAO.exe`) is recommended before major Milestone 3 refactors.
3. **Planned Milestone 3 Work (Not Implemented Yet — see [implementation_plan.md](file:///<redacted>/.gemini/antigravity/brain/b99d604c-90be-4f71-82e9-660fbda0c9fa/implementation_plan.md)):**
   - **`crates/ble-linux`:** Direct BlueZ D-Bus GATT HID peripheral on Linux so `Linux <-> iPad` works independently when Windows is turned off (also supports custom BLE name `"EEAAO"` natively on Linux BlueZ).
   - **`crates/input-mac`:** CoreGraphics `CGEvent` + `NSPasteboard` backend for macOS nodes.
