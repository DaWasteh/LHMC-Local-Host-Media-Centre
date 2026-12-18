#!/usr/bin/env bash
set -euo pipefail

# Build & install LHMC Media-Core Server + Native Desktop Hub on Ubuntu / Debian Linux
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"

echo "=== [1/4] Installiere Ubuntu-Abhaengigkeiten (WebKitGTK, GTK3, AppIndicator, FFmpeg, Build-Tools) ==="
if command -v apt-get >/dev/null 2>&1; then
  sudo apt-get update
  sudo apt-get install -y \
    build-essential pkg-config libssl-dev \
    libgtk-3-dev libwebkit2gtk-4.1-dev libsoup-3.0-dev libjavascriptcoregtk-4.1-dev \
    libayatana-appindicator3-dev libxdo-dev \
    ffmpeg curl
fi

if ! command -v cargo >/dev/null 2>&1; then
  echo "Bitte zuerst Rust installieren: curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"
  exit 1
fi

echo "=== [2/4] Baue Web-UI (falls Node/npm vorhanden) ==="
if command -v npm >/dev/null 2>&1; then
  (cd apps/lhmc_web && npm ci && npm run build)
else
  echo "[INFO] Nutze vorab gebaute Web-Assets aus apps/lhmc_web/dist"
fi

echo "=== [3/4] Baue lhmc-core (Server) & lhmc-hub (Desktop-App) im Release-Modus ==="
cargo build --release -p lhmc-core -p lhmc-hub

echo "=== [4/4] Erstelle Ubuntu-Desktop-Starter (LHMC Hub) ==="
INSTALL_BIN="${HOME}/.local/bin"
ICON_DIR="${HOME}/.local/share/icons/hicolor/512x512/apps"
APP_DIR="${HOME}/.local/share/applications"
mkdir -p "$INSTALL_BIN" "$ICON_DIR" "$APP_DIR"

cp target/release/lhmc-core "$INSTALL_BIN/lhmc-core"
cp target/release/lhmc-hub "$INSTALL_BIN/lhmc-hub"
cp apps/lhmc_web/public/icon-512.png "$ICON_DIR/lhmc-hub.png"

cat > "$APP_DIR/lhmc-hub.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=LHMC Hub
Comment=LHMC – Local Host Media Centre
Exec=${INSTALL_BIN}/lhmc-hub
Icon=lhmc-hub
Terminal=false
Categories=AudioVideo;Video;Player;
StartupWMClass=lhmc-hub
EOF

chmod +x "$INSTALL_BIN/lhmc-core" "$INSTALL_BIN/lhmc-hub" "$APP_DIR/lhmc-hub.desktop"
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APP_DIR" || true

echo ""
echo "[OK] Fertig! Du kannst jetzt:"
echo "  - Desktop-Hub starten:  lhmc-hub  (oder im Ubuntu-App-Menue nach 'LHMC Hub' suchen)"
echo "  - Server lokal starten: ./scripts/linux/start-lhmc.sh"
