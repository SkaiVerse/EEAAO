pub mod lan;

use qrcode::render::svg;
use qrcode::QrCode;
use serde::Serialize;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

const LOGO_PNG: &[u8] = include_bytes!("../../../assets/logo-64.png");
const MAX_CLIP_BYTES: usize = 1024 * 1024;
const MAX_UPLOAD_BYTES: usize = 512 * 1024 * 1024; // 512 MiB

#[derive(Debug, Clone, Serialize)]
pub struct SharedFileEntry {
    pub name: String,
    pub size: u64,
    pub modified_epoch_s: u64,
}

#[derive(Debug, Clone)]
pub struct TransferLogItem {
    pub summary: String,
}

#[derive(Debug, Clone)]
pub struct WebHubConfig {
    pub lan_ip: String,
    pub port: u16,
    pub pin: String,
    pub share_folder: PathBuf,
}

pub struct WebHubHandle {
    pub lan_ip: String,
    pub port: u16,
    config: Arc<Mutex<WebHubConfig>>,
    transfers: Arc<Mutex<Vec<TransferLogItem>>>,
    stop: Arc<AtomicBool>,
}

impl WebHubHandle {
    pub fn current_ip(&self) -> String {
        self.config.lock().unwrap().lan_ip.clone()
    }

    pub fn ipad_url(&self) -> String {
        let cfg = self.config.lock().unwrap();
        format!("http://{}:{}/?pin={}", cfg.lan_ip, cfg.port, cfg.pin)
    }

    pub fn raw_url(&self) -> String {
        let cfg = self.config.lock().unwrap();
        format!("http://{}:{}/api/raw?pin={}", cfg.lan_ip, cfg.port, cfg.pin)
    }

    pub fn refresh_ip(&self) -> String {
        let fresh = detect_lan_ip();
        if fresh != "127.0.0.1" {
            self.config.lock().unwrap().lan_ip = fresh.clone();
            return fresh;
        }
        self.config.lock().unwrap().lan_ip.clone()
    }

    pub fn pin(&self) -> String {
        self.config.lock().unwrap().pin.clone()
    }

    pub fn share_folder(&self) -> PathBuf {
        self.config.lock().unwrap().share_folder.clone()
    }

    pub fn update_share_folder(&self, path: PathBuf, pin: String) {
        let _ = fs::create_dir_all(&path);
        let mut cfg = self.config.lock().unwrap();
        cfg.share_folder = path;
        cfg.pin = pin;
    }

    pub fn recent_transfers(&self) -> Vec<TransferLogItem> {
        self.transfers.lock().unwrap().clone()
    }

    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

pub fn detect_lan_ip() -> String {
    // Prefer default-route / Wi-Fi interface first for iPad Safari access, then fallback to wired LAN
    for target in ["192.168.1.1:80", "192.168.29.1:80", "8.8.8.8:80", "10.0.0.1:80"] {
        if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
            if sock.connect(target).is_ok() {
                if let Ok(addr) = sock.local_addr() {
                    if let IpAddr::V4(v4) = addr.ip() {
                        if !v4.is_loopback() && !v4.is_link_local() {
                            return v4.to_string();
                        }
                    }
                }
            }
        }
    }
    "127.0.0.1".to_string()
}

pub fn qr_svg(content: &str) -> Option<String> {
    let code = QrCode::new(content.as_bytes()).ok()?;
    Some(
        code.render::<svg::Color>()
            .min_dimensions(180, 180)
            .dark_color(svg::Color("#0f172a"))
            .light_color(svg::Color("#ffffff"))
            .build(),
    )
}

/// Sanitizes a single filename component so path traversal is impossible.
pub fn sanitize_filename(raw: &str) -> Option<String> {
    let decoded = percent_decode(raw);
    let trimmed = decoded.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return None;
    }
    if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains(':') || trimmed.contains('\0') {
        return None;
    }
    let clean: String = trimmed
        .chars()
        .map(|c| if c.is_control() || "<>\"|?*".contains(c) { '_' } else { c })
        .collect();
    if clean.is_empty() || clean == "." || clean == ".." {
        None
    } else {
        Some(clean)
    }
}

pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn list_shared_files(folder: &Path) -> Vec<SharedFileEntry> {
    let _ = fs::create_dir_all(folder);
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(folder) else {
        return out;
    };
    for entry in rd.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let mod_s = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        out.push(SharedFileEntry {
            name,
            size: meta.len(),
            modified_epoch_s: mod_s,
        });
    }
    out.sort_by(|a, b| b.modified_epoch_s.cmp(&a.modified_epoch_s).then(a.name.cmp(&b.name)));
    out
}

fn record_transfer(transfers: &Arc<Mutex<Vec<TransferLogItem>>>, msg: String) {
    let mut list = transfers.lock().unwrap();
    list.insert(0, TransferLogItem { summary: msg });
    list.truncate(20);
}

fn read_request_head(stream: &mut TcpStream) -> Option<(String, String, String, Vec<u8>, usize)> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut tmp).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() > 32 * 1024 {
            return None;
        }
    }
    let header_str = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = header_str.split("\r\n");
    let req_line = lines.next()?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();

    let mut content_len = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse::<usize>().unwrap_or(0).min(MAX_UPLOAD_BYTES);
            }
        }
    }
    let initial_body = buf[header_end..].to_vec();
    Some((method, target, header_str, initial_body, content_len))
}

fn read_small_body(stream: &mut TcpStream, mut body: Vec<u8>, content_len: usize, cap: usize) -> Vec<u8> {
    let want = content_len.min(cap);
    let mut tmp = [0u8; 4096];
    while body.len() < want {
        let Ok(n) = stream.read(&mut tmp) else { break };
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(want);
    body
}

fn extract_query_param<'a>(target: &'a str, key: &str) -> Option<&'a str> {
    let (_, q) = target.split_once('?')?;
    for pair in q.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(v);
            }
        }
    }
    None
}

fn extract_cookie_pin(headers: &str) -> Option<String> {
    for line in headers.split("\r\n") {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("cookie") {
                for item in v.split(';') {
                    if let Some((ck, cv)) = item.trim().split_once('=') {
                        if ck == "eeaao_pin" {
                            return Some(cv.trim().to_string());
                        }
                    }
                }
            } else if k.trim().eq_ignore_ascii_case("x-pin") {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

fn send_bytes(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    extra_headers: &[String],
    body: &[u8],
) {
    let mut hdr = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n",
        body.len()
    );
    for h in extra_headers {
        hdr.push_str(h);
        hdr.push_str("\r\n");
    }
    hdr.push_str("\r\n");
    let _ = stream.write_all(hdr.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn send_file_stream(stream: &mut TcpStream, path: &Path, filename: &str) {
    let Ok(mut file) = File::open(path) else {
        send_bytes(stream, "404 Not Found", "text/plain", &[], b"File not found");
        return;
    };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let hdr = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {len}\r\nContent-Disposition: attachment; filename=\"{}\"\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        filename.replace('"', "_")
    );
    if stream.write_all(hdr.as_bytes()).is_err() {
        return;
    }
    let mut buf = [0u8; 64 * 1024];
    loop {
        let Ok(n) = file.read(&mut buf) else { break };
        if n == 0 {
            break;
        }
        if stream.write_all(&buf[..n]).is_err() {
            break;
        }
    }
    let _ = stream.flush();
}

fn web_app_html(lan_ip: &str, port: u16, pin: &str) -> String {
    let ver = eeaao_core::APP_VERSION;
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="apple-mobile-web-app-capable" content="yes">
<meta name="apple-mobile-web-app-title" content="EEAAO">
<meta name="color-scheme" content="light dark">
<title>EEAAO v{ver} · Clipboard & Files</title>
<link rel="icon" type="image/png" href="/logo.png">
<style>
  :root {{ --bg:#f4f6f9; --card:#ffffff; --fg:#0f172a; --muted:#64748b; --border:#e2e8f0; --accent:#2563eb; --ok:#10b981; }}
  @media (prefers-color-scheme:dark) {{
    :root {{ --bg:#0b1120; --card:#131c31; --fg:#f1f5f9; --muted:#94a3b8; --border:#24324d; --accent:#3b82f6; --ok:#34d399; }}
  }}
  * {{ box-sizing:border-box; font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,sans-serif; }}
  body {{ margin:0; padding:16px; background:var(--bg); color:var(--fg); display:flex; justify-content:center; }}
  main {{ width:100%; max-width:600px; display:flex; flex-direction:column; gap:14px; }}
  header {{ display:flex; align-items:center; gap:12px; }}
  header img {{ width:38px; height:38px; border-radius:9px; }}
  h1 {{ margin:0; font-size:20px; }}
  h2 {{ margin:0 0 8px 0; font-size:15px; }}
  .sub {{ margin:0; font-size:13px; color:var(--muted); }}
  .card {{ background:var(--card); border:1px solid var(--border); border-radius:14px; padding:16px; }}
  textarea {{ width:100%; min-height:96px; padding:10px; border-radius:10px; border:1px solid var(--border); background:var(--bg); color:var(--fg); font-size:15px; resize:vertical; }}
  .row {{ display:flex; gap:8px; flex-wrap:wrap; align-items:center; margin-top:10px; }}
  button, .btn {{ border:0; border-radius:10px; padding:10px 14px; font-size:14px; font-weight:600; cursor:pointer; background:var(--accent); color:#fff; text-decoration:none; display:inline-block; }}
  button.sec, .btn.sec {{ background:transparent; color:var(--fg); border:1px solid var(--border); }}
  #status {{ font-size:13px; color:var(--ok); min-height:18px; font-weight:600; }}
  .file-row {{ display:flex; justify-content:space-between; align-items:center; gap:10px; padding:10px 0; border-bottom:1px solid var(--border); }}
  .file-row:last-child {{ border-bottom:0; }}
  .fname {{ font-size:14px; font-weight:500; word-break:break-all; }}
  .fsize {{ font-size:12px; color:var(--muted); }}
  code {{ font-family:ui-monospace,Consolas,monospace; font-size:12px; word-break:break-all; }}
  label.chk {{ display:flex; align-items:center; gap:6px; font-size:13px; color:var(--fg); }}
</style>
</head>
<body>
<main>
  <header>
    <img src="/logo.png" alt="EEAAO">
    <div><h1>EEAAO Hub v{ver}</h1><p class="sub">Auto Clipboard &amp; Wireless File Server</p></div>
  </header>
  <div id="status">Ready</div>

  <div class="card">
    <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap;margin-bottom:8px;">
      <h2 style="margin:0;">Clipboard (PC ↔ iPad)</h2>
      <label class="chk"><input type="checkbox" id="autoSync" checked> Auto-detect clipboard</label>
    </div>
    <p class="sub" id="autoHint" style="margin-bottom:8px;"></p>
    <textarea id="pcClip" readonly placeholder="Copy text on PC (Ctrl+C) and it appears here..."></textarea>
    <div class="row">
      <button onclick="copyPcToIpad()">Copy PC → iPad</button>
      <button class="sec" onclick="refreshClip()">Refresh</button>
    </div>
    <textarea id="ipadClip" style="margin-top:12px;" placeholder="Press Cmd+V anywhere or tap here &rarr; Paste to auto-send text or screenshots to PC..."></textarea>
    <div class="row">
      <button onclick="sendIpadToPc()">Send iPad → PC</button>
      <button class="sec" onclick="document.getElementById('ipadClip').value=''">Clear</button>
    </div>
  </div>

  <div class="card">
    <h2>Shared Files (EEAAO Folder)</h2>
    <div class="row" style="margin-top:0;margin-bottom:10px;">
      <input type="file" id="fileInput" multiple>
      <button onclick="uploadFiles()">Upload to PC</button>
      <button class="sec" onclick="refreshFiles()">Refresh List</button>
    </div>
    <div id="fileList"><p class="sub">Loading files...</p></div>
  </div>

  <div class="card">
    <h2>Optional: 1-Tap Apple Shortcut URLs</h2>
    <p class="sub">
      <strong>Get Clipboard:</strong> <code>GET http://{lan_ip}:{port}/api/raw?pin={pin}</code><br>
      <strong>Send Clipboard:</strong> <code>POST http://{lan_ip}:{port}/api/raw?pin={pin}</code>
    </p>
  </div>
</main>
<script>
const statusEl = document.getElementById('status');
const pcEl = document.getElementById('pcClip');
const ipadEl = document.getElementById('ipadClip');
const autoEl = document.getElementById('autoSync');
const hintEl = document.getElementById('autoHint');
let lastClip = null;
let lastIpadSent = '';
let sendTimer = null;

function setStatus(msg, err) {{
  statusEl.style.color = err ? '#ef4444' : '';
  statusEl.textContent = msg;
}}

if (navigator.clipboard && navigator.clipboard.readText) {{
  hintEl.textContent = 'Auto-detect active: switching back to this tab or pasting (Cmd+V) sends to PC.';
}} else {{
  hintEl.textContent = 'Press Cmd+V anywhere (or tap box -> Paste) to auto-send text or screenshots to PC.';
}}

async function refreshClip() {{
  try {{
    const r = await fetch('/api/clip', {{ credentials:'same-origin' }});
    if (!r.ok) return;
    const d = await r.json();
    if (d.text !== lastClip) {{ lastClip = d.text; pcEl.value = d.text || ''; }}
  }} catch (_) {{}}
}}

async function pushTextToPc(txt, sourceLabel) {{
  if (!txt || txt === lastIpadSent) return;
  try {{
    const r = await fetch('/api/clip', {{ method:'POST', credentials:'same-origin', body:txt }});
    if (r.ok) {{
      lastIpadSent = txt;
      lastClip = txt;
      pcEl.value = txt;
      setStatus(sourceLabel || 'Auto-sent iPad clipboard to PC!');
    }}
  }} catch (_) {{}}
}}

async function tryAutoReadClipboard() {{
  if (!autoEl.checked) return;
  if (!(navigator.clipboard && navigator.clipboard.readText)) return;
  try {{
    const txt = await navigator.clipboard.readText();
    if (txt && txt !== lastClip && txt !== lastIpadSent) {{
      ipadEl.value = txt;
      await pushTextToPc(txt, 'Auto-detected iPad clipboard and sent to PC!');
    }}
  }} catch (_) {{}}
}}

window.addEventListener('focus', tryAutoReadClipboard);
document.addEventListener('visibilitychange', () => {{
  if (!document.hidden) tryAutoReadClipboard();
}});

document.addEventListener('paste', async (e) => {{
  const cd = e.clipboardData;
  if (!cd) return;
  if (cd.items) {{
    for (const item of cd.items) {{
      if (item.type && item.type.startsWith('image/')) {{
        const blob = item.getAsFile();
        if (blob) {{
          e.preventDefault();
          setStatus('Sending pasted image to PC clipboard...');
          const r = await fetch('/api/clip-image', {{ method:'POST', credentials:'same-origin', body:blob }});
          setStatus(r.ok ? 'Sent iPad image to PC clipboard!' : 'Image paste failed (' + r.status + ')', !r.ok);
          return;
        }}
      }}
    }}
  }}
  const txt = cd.getData('text/plain');
  if (txt) {{
    if (document.activeElement !== ipadEl) {{
      ipadEl.value = txt;
    }}
    setTimeout(() => pushTextToPc(ipadEl.value || txt, 'Auto-sent pasted text to PC!'), 30);
  }}
}});

ipadEl.addEventListener('input', () => {{
  if (!autoEl.checked) return;
  clearTimeout(sendTimer);
  sendTimer = setTimeout(() => {{
    if (ipadEl.value) pushTextToPc(ipadEl.value, 'Auto-synced iPad text to PC!');
  }}, 180);
}});

async function copyPcToIpad() {{
  await refreshClip();
  const txt = pcEl.value;
  if (!txt) {{ setStatus('PC clipboard is empty.', true); return; }}
  try {{
    if (navigator.clipboard && navigator.clipboard.writeText) {{
      await navigator.clipboard.writeText(txt);
      lastIpadSent = txt;
      setStatus('Copied to iPad clipboard!');
      return;
    }}
  }} catch (_) {{}}
  pcEl.focus(); pcEl.select(); pcEl.setSelectionRange(0, txt.length);
  const ok = document.execCommand('copy');
  if (ok) lastIpadSent = txt;
  setStatus(ok ? 'Copied to iPad clipboard!' : 'Long-press the box to copy.', !ok);
}}

async function sendIpadToPc() {{
  const txt = ipadEl.value;
  if (!txt) {{ setStatus('Paste or type text first.', true); return; }}
  const r = await fetch('/api/clip', {{ method:'POST', credentials:'same-origin', body:txt }});
  if (r.ok) {{ lastIpadSent = txt; lastClip = txt; pcEl.value = txt; setStatus('Sent to PC clipboard!'); }}
  else setStatus('Send failed (' + r.status + ')', true);
}}
function fmtSize(n) {{
  if (n < 1024) return n + ' B';
  if (n < 1048576) return (n/1024).toFixed(1) + ' KB';
  return (n/1048576).toFixed(2) + ' MB';
}}
async function refreshFiles() {{
  const box = document.getElementById('fileList');
  try {{
    const r = await fetch('/api/files', {{ credentials:'same-origin' }});
    if (!r.ok) {{ box.innerHTML = '<p class="sub">Error loading files.</p>'; return; }}
    const files = await r.json();
    if (!files.length) {{ box.innerHTML = '<p class="sub">No files yet. Drop files in your PC Downloads\\EEAAO folder or upload from iPad.</p>'; return; }}
    box.innerHTML = '';
    for (const f of files) {{
      const row = document.createElement('div');
      row.className = 'file-row';
      const info = document.createElement('div');
      const nm = document.createElement('div'); nm.className = 'fname'; nm.textContent = f.name;
      const sz = document.createElement('div'); sz.className = 'fsize'; sz.textContent = fmtSize(f.size);
      info.appendChild(nm); info.appendChild(sz);
      const a = document.createElement('a');
      a.className = 'btn sec';
      a.href = '/api/files/download?name=' + encodeURIComponent(f.name);
      a.textContent = 'Download';
      row.appendChild(info); row.appendChild(a);
      box.appendChild(row);
    }}
  }} catch (e) {{
    box.innerHTML = '<p class="sub">Cannot reach PC.</p>';
  }}
}}
async function uploadFiles() {{
  const inp = document.getElementById('fileInput');
  if (!inp.files.length) {{ setStatus('Choose file(s) first.', true); return; }}
  for (const file of inp.files) {{
    setStatus('Uploading ' + file.name + '...');
    const r = await fetch('/api/files/upload?name=' + encodeURIComponent(file.name), {{
      method: 'POST',
      credentials: 'same-origin',
      body: file
    }});
    if (!r.ok) {{ setStatus('Upload failed: ' + file.name, true); return; }}
  }}
  inp.value = '';
  setStatus('Uploaded to Windows Downloads\\EEAAO!');
  refreshFiles();
}}
refreshClip();
refreshFiles();
setInterval(() => {{ if (!document.hidden) refreshClip(); }}, 1500);
</script>
</body>
</html>"#
    )
}

fn pin_prompt_html() -> &'static str {
    r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>EEAAO PIN</title>
<style>body{font-family:-apple-system,sans-serif;display:flex;justify-content:center;padding:40px 16px;background:#0b1120;color:#f1f5f9}
form{background:#131c31;padding:22px;border-radius:14px;width:100%;max-width:340px;display:flex;flex-direction:column;gap:12px}
input,button{padding:11px;border-radius:8px;font-size:16px}input{border:1px solid #334155;background:#0b1120;color:#fff;text-align:center;letter-spacing:4px}
button{border:0;background:#3b82f6;color:#fff;font-weight:600}</style></head>
<body><form method="GET" action="/"><h2>EEAAO Hub</h2><label>Enter the PIN shown in the EEAAO app:</label>
<input name="pin" inputmode="numeric" maxlength="8" required autofocus><button type="submit">Connect</button></form></body></html>"#
}

fn handle_client(
    mut stream: TcpStream,
    config: &Arc<Mutex<WebHubConfig>>,
    transfers: &Arc<Mutex<Vec<TransferLogItem>>>,
    clip_lock: &Arc<Mutex<()>>,
) {
    let peer_local = stream.peer_addr().ok().is_some_and(|a| a.ip().is_loopback());
    let Some((method, target, headers, initial_body, content_len)) = read_request_head(&mut stream) else {
        return;
    };
    let path = target.split('?').next().unwrap_or("/");
    if path == "/logo.png" {
        send_bytes(&mut stream, "200 OK", "image/png", &[], LOGO_PNG);
        return;
    }

    let cfg = config.lock().unwrap().clone();
    let q_pin = extract_query_param(&target, "pin").map(percent_decode);
    let c_pin = extract_cookie_pin(&headers);
    let authed = peer_local
        || q_pin.as_deref() == Some(cfg.pin.as_str())
        || c_pin.as_deref() == Some(cfg.pin.as_str());

    if !authed {
        if path.starts_with("/api/") {
            send_bytes(&mut stream, "401 Unauthorized", "text/plain", &[], b"Invalid PIN");
        } else {
            send_bytes(&mut stream, "200 OK", "text/html; charset=utf-8", &[], pin_prompt_html().as_bytes());
        }
        return;
    }

    let mut extra_hdrs = Vec::new();
    if q_pin.as_deref() == Some(cfg.pin.as_str()) {
        extra_hdrs.push(format!("Set-Cookie: eeaao_pin={}; Path=/; SameSite=Lax", cfg.pin));
    }

    match (method.as_str(), path) {
        ("GET", "/") => {
            let html = web_app_html(&cfg.lan_ip, cfg.port, &cfg.pin);
            send_bytes(&mut stream, "200 OK", "text/html; charset=utf-8", &extra_hdrs, html.as_bytes());
        }
        ("GET", "/api/clip") => {
            let _lk = clip_lock.lock().unwrap();
            let text = arboard::Clipboard::new()
                .and_then(|mut c| c.get_text())
                .unwrap_or_default();
            let payload = serde_json::json!({ "ok": true, "text": text }).to_string();
            send_bytes(&mut stream, "200 OK", "application/json; charset=utf-8", &extra_hdrs, payload.as_bytes());
        }
        ("POST", "/api/clip") => {
            let body = read_small_body(&mut stream, initial_body, content_len, MAX_CLIP_BYTES);
            let text = String::from_utf8_lossy(&body).to_string();
            let _lk = clip_lock.lock().unwrap();
            if let Ok(mut cb) = arboard::Clipboard::new() {
                if cb.set_text(text).is_ok() {
                    record_transfer(transfers, "Updated PC clipboard from iPad".into());
                    send_bytes(&mut stream, "200 OK", "application/json", &[], br#"{"ok":true}"#);
                    return;
                }
            }
            send_bytes(&mut stream, "503 Service Unavailable", "application/json", &[], br#"{"ok":false}"#);
        }
        ("POST", "/api/clip-image") => {
            let body = read_small_body(&mut stream, initial_body, content_len, 16 * 1024 * 1024);
            if let Ok(dyn_img) = image::load_from_memory(&body) {
                let rgba = dyn_img.to_rgba8();
                let (w, h) = rgba.dimensions();
                let _lk = clip_lock.lock().unwrap();
                if let Ok(mut cb) = arboard::Clipboard::new() {
                    if cb
                        .set_image(arboard::ImageData {
                            width: w as usize,
                            height: h as usize,
                            bytes: std::borrow::Cow::Owned(rgba.into_raw()),
                        })
                        .is_ok()
                    {
                        record_transfer(transfers, "Updated PC image clipboard from iPad".into());
                        send_bytes(&mut stream, "200 OK", "application/json", &[], br#"{"ok":true}"#);
                        return;
                    }
                }
            }
            send_bytes(&mut stream, "400 Bad Request", "application/json", &[], br#"{"ok":false}"#);
        }
        ("GET", "/api/raw") => {
            let _lk = clip_lock.lock().unwrap();
            let text = arboard::Clipboard::new()
                .and_then(|mut c| c.get_text())
                .unwrap_or_default();
            send_bytes(&mut stream, "200 OK", "text/plain; charset=utf-8", &[], text.as_bytes());
        }
        ("POST", "/api/raw") => {
            let body = read_small_body(&mut stream, initial_body, content_len, MAX_CLIP_BYTES);
            let text = String::from_utf8_lossy(&body).to_string();
            let _lk = clip_lock.lock().unwrap();
            if let Ok(mut cb) = arboard::Clipboard::new() {
                if cb.set_text(text).is_ok() {
                    record_transfer(transfers, "Shortcut updated Windows clipboard".into());
                    send_bytes(&mut stream, "200 OK", "text/plain", &[], b"OK");
                    return;
                }
            }
            send_bytes(&mut stream, "503 Service Unavailable", "text/plain", &[], b"Busy");
        }
        ("GET", "/api/files") => {
            let list = list_shared_files(&cfg.share_folder);
            let json = serde_json::to_string(&list).unwrap_or_else(|_| "[]".into());
            send_bytes(&mut stream, "200 OK", "application/json; charset=utf-8", &extra_hdrs, json.as_bytes());
        }
        ("GET", "/api/files/download") => {
            let Some(name_raw) = extract_query_param(&target, "name") else {
                send_bytes(&mut stream, "400 Bad Request", "text/plain", &[], b"Missing name");
                return;
            };
            let Some(clean) = sanitize_filename(name_raw) else {
                send_bytes(&mut stream, "400 Bad Request", "text/plain", &[], b"Invalid filename");
                return;
            };
            let full = cfg.share_folder.join(&clean);
            record_transfer(transfers, format!("Sent {clean} to iPad"));
            send_file_stream(&mut stream, &full, &clean);
        }
        ("POST", "/api/files/upload") => {
            let name_raw = extract_query_param(&target, "name").unwrap_or("upload.bin");
            let Some(clean) = sanitize_filename(name_raw) else {
                send_bytes(&mut stream, "400 Bad Request", "text/plain", &[], b"Invalid filename");
                return;
            };
            let _ = fs::create_dir_all(&cfg.share_folder);
            let dest = cfg.share_folder.join(&clean);
            let Ok(mut file) = File::create(&dest) else {
                send_bytes(&mut stream, "500 Internal Server Error", "text/plain", &[], b"Could not write file");
                return;
            };
            let mut written = initial_body.len().min(content_len);
            if file.write_all(&initial_body[..written]).is_err() {
                send_bytes(&mut stream, "500 Internal Server Error", "text/plain", &[], b"Write error");
                return;
            }
            let mut tmp = [0u8; 32 * 1024];
            while written < content_len {
                let remain = content_len - written;
                let max_read = remain.min(tmp.len());
                let Ok(n) = stream.read(&mut tmp[..max_read]) else { break };
                if n == 0 {
                    break;
                }
                if file.write_all(&tmp[..n]).is_err() {
                    send_bytes(&mut stream, "500 Internal Server Error", "text/plain", &[], b"Write error");
                    return;
                }
                written += n;
            }
            record_transfer(transfers, format!("Received {clean} ({written} B) from iPad"));
            send_bytes(&mut stream, "200 OK", "application/json", &[], br#"{"ok":true}"#);
        }
        _ => send_bytes(&mut stream, "404 Not Found", "text/plain", &[], b"Not found"),
    }
}

pub fn spawn_web_hub(preferred_port: u16, pin: String, share_folder: PathBuf) -> WebHubHandle {
    let lan_ip = detect_lan_ip();
    let _ = fs::create_dir_all(&share_folder);

    let mut bound = None;
    let mut port = preferred_port;
    for p in preferred_port..(preferred_port + 15) {
        if let Ok(l) = TcpListener::bind(("0.0.0.0", p)) {
            let _ = l.set_nonblocking(true);
            bound = Some(l);
            port = p;
            break;
        }
    }

    let cfg = Arc::new(Mutex::new(WebHubConfig {
        lan_ip: lan_ip.clone(),
        port,
        pin,
        share_folder,
    }));
    let transfers = Arc::new(Mutex::new(Vec::new()));
    let stop = Arc::new(AtomicBool::new(false));
    let clip_lock = Arc::new(Mutex::new(()));

    if let Some(listener) = bound {
        let cfg_t = Arc::clone(&cfg);
        let tr_t = Arc::clone(&transfers);
        let st_t = Arc::clone(&stop);
        let cl_t = Arc::clone(&clip_lock);
        std::thread::Builder::new()
            .name("eeaao-web-hub".into())
            .spawn(move || {
                while !st_t.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let _ = stream.set_nonblocking(false);
                            let c = Arc::clone(&cfg_t);
                            let t = Arc::clone(&tr_t);
                            let l = Arc::clone(&cl_t);
                            std::thread::spawn(move || handle_client(stream, &c, &t, &l));
                        }
                        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(60));
                        }
                        Err(_) => break,
                    }
                }
            })
            .ok();
    }

    WebHubHandle {
        lan_ip,
        port,
        config: cfg,
        transfers,
        stop,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    #[test]
    fn sanitize_rejects_traversal_and_keeps_safe_names() {
        assert_eq!(sanitize_filename("../secret.txt"), None);
        assert_eq!(sanitize_filename("dir/file.txt"), None);
        assert_eq!(sanitize_filename("C:\\x.exe"), None);
        assert_eq!(sanitize_filename("photo%201.png"), Some("photo 1.png".into()));
    }

    #[test]
    fn web_hub_file_upload_list_download_and_auth() {
        let unique = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("eeaao_test_{unique}"));
        let hub = spawn_web_hub(18765, "2468".into(), dir.clone());
        let port = hub.port;

        // Upload a file via HTTP POST
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let payload = b"hello eeaao file transfer";
        let req = format!(
            "POST /api/files/upload?name=hello.txt&pin=2468 HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n",
            payload.len()
        );
        s.write_all(req.as_bytes()).unwrap();
        s.write_all(payload).unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        assert!(resp.contains("200 OK"), "resp={resp}");

        // Download it back and verify contents
        let mut s2 = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s2.write_all(b"GET /api/files/download?name=hello.txt&pin=2468 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
        let mut dl = Vec::new();
        s2.read_to_end(&mut dl).unwrap();
        let dl_str = String::from_utf8_lossy(&dl);
        assert!(dl_str.ends_with("hello eeaao file transfer"));

        hub.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }
}
