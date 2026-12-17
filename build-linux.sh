#!/usr/bin/env bash
set -euo pipefail

echo "=== EEAAO v0.4.6 Installer for Linux Mint ==="
if ! command -v cargo >/dev/null 2>&1; then
  echo "[1/3] Installing Rust toolchain (one-time setup)..."
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
  export PATH="$HOME/.cargo/bin:$PATH"
  if [ -f "$HOME/.cargo/env" ]; then
    . "$HOME/.cargo/env"
  fi
fi

echo "[2/3] Building EEAAO (this takes ~1-2 minutes the first time)..."
cargo build --release --bin EEAAO

echo "[3/3] Creating Desktop, Menu & Autostart shortcuts with EEAAO icon..."
pkill -x EEAAO >/dev/null 2>&1 || true
sleep 0.4
mkdir -p "$HOME/.local/bin" "$HOME/.local/share/icons" "$HOME/.local/share/applications" "$HOME/.config/autostart" "$HOME/Desktop"
cp target/release/EEAAO "$HOME/.local/bin/EEAAO"
chmod +x "$HOME/.local/bin/EEAAO"
cp assets/logo-256.png "$HOME/.local/share/icons/eeaao.png"

cat > "$HOME/.local/share/applications/eeaao.desktop" <<EOF
[Desktop Entry]
Name=EEAAO
Comment=Multi-Device Control, Clipboard & File Hub
Exec=$HOME/.local/bin/EEAAO
Icon=$HOME/.local/share/icons/eeaao.png
Terminal=false
Type=Application
Categories=Utility;Network;
EOF

cp "$HOME/.local/share/applications/eeaao.desktop" "$HOME/Desktop/EEAAO.desktop"
chmod +x "$HOME/Desktop/EEAAO.desktop"

# Auto-start silently in tray after desktop/network settle (5s delay)
cat > "$HOME/.config/autostart/eeaao.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=EEAAO
Comment=EEAAO Multi-Device Control & File Hub
Exec=$HOME/.local/bin/EEAAO --background
Icon=$HOME/.local/share/icons/eeaao.png
Terminal=false
X-GNOME-Autostart-enabled=true
X-GNOME-Autostart-Delay=5
EOF

echo "Done! Launching EEAAO..."
if command -v ufw >/dev/null 2>&1; then
  echo "Note: If Linux firewall (ufw) is enabled and you switch Linux to Server/Host, run:"
  echo "  sudo ufw allow 24810/tcp && sudo ufw allow 24811/udp && sudo ufw allow 8765/tcp"
fi
nohup "$HOME/.local/bin/EEAAO" >/dev/null 2>&1 &