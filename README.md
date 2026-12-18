<p align="center">
  <img src="LHMC-Logo.jpeg" alt="LHMC – Local Host Media Centre" width="760" />
</p>

<h1 align="center">LHMC – Local Host Media Centre</h1>

<p align="center">
  Eine kompromisslos schnelle, 100&nbsp;% lokal betriebene Medien-Plattform für eigene <b>Filme</b>, <b>Serien</b>, <b>Anime</b>, <b>Musik</b>, <b>Bücher (.epub)</b>, <b>Hörbücher</b>, <b>Kamera-RAW-Fotos</b> &amp; <b>Heimvideos</b> — ohne Cloud-Zwang, ohne Accounts, ohne Telemetrie.
</p>

<p align="center">
  <a href="https://github.com/DaWasteh/LHMC-Local-Host-Media-Centre/releases"><img src="https://img.shields.io/badge/version-0.0.6-e50914?style=flat-square" alt="Version 0.0.6" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue?style=flat-square" alt="MIT License" /></a>
  <a href="https://github.com/DaWasteh/LHMC-Local-Host-Media-Centre/actions/workflows/ci.yml"><img src="https://github.com/DaWasteh/LHMC-Local-Host-Media-Centre/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://github.com/DaWasteh/LHMC-Local-Host-Media-Centre/actions/workflows/release.yml"><img src="https://img.shields.io/badge/releases-Win%20%7C%20Linux%20%7C%20macOS%20%7C%20Android%20%7C%20webOS-22c55e?style=flat-square" alt="Platforms" /></a>
</p>

---

## Highlights

- **100 % Lokal & Privacy-First:** Läuft komplett im eigenen Heimnetz (`_lhmc._tcp.local.` mDNS Auto-Discovery & QR-Kopplung). Keine Cloud, keine Accounts, kein Tracking.
- **Universelle Mediathek:** Filme (inkl. Franchise-Sammlungen), Serien, Anime, Musik (Spotify-ähnlicher Player mit Alben, Playlists, Queue & MediaSession), E-Books (`.epub` Reader mit Fortschritt & Inhaltsverzeichnis), Hörbücher, Musikvideos, Kamera-RAW+JPEG-Alben (`.CR3`, `.CR2`, `.NEF`, `.ARW`, `.DNG` inkl. automatischer Deduplizierung) sowie eigene Kamera-Videos & Audio-Aufnahmen.
- **Native Server-Tray-App (`lhmc-server`):** Status-Dashboard mit Dark/Light-Theme, Live-Scan-Fortschritt, aktive Clients & HTTP-Metriken, Hardware-Encoder-Anzeige, Live-Log-Viewer mit Filter & Export, QR-Code für Mobilgeräte/TV und optionalem Windows-Autostart — ohne störendes Terminal-Fenster.
- **Direct Play First + GPU-Transcoding:** Spielt kompatible Dateien direkt per HTTP Range ab (`~0 % CPU`), remuxt verlustfrei bei Container-/Audio-Unterschieden und nutzt automatisch GPU-Encoder (**NVIDIA NVENC**, **Intel QSV**, **AMD AMF**, **Linux VAAPI**, **macOS VideoToolbox**) mit sauberem `libx264`-Fallback.
- **Komfort-Funktionen fürs Heimkino:**
  - Automatische **Skip Intro / Recap / Outro / Credits**-Erkennung (Kapitel + Audio-Fingerprinting)
  - **Auto Black-Bar Crop** (erkennt Cinemascope-Letterbox-Balken für 21:9/Ultrawide & moderne Smartphones)
  - **Multi-Profile & Jugendschutz:** Haushaltsprofile, verknüpfte Duo-/Familien-Watchlists, Kinderprofile mit Eltern-PIN, Zeitlimit & Schlafenszeit
  - **Offline-Laufwerks-Toleranz & BLAKE3-Fingerprints:** Abgesteckte USB-Platten oder NAS im Standby verlieren weder Fortschritte noch Bewertungen; HDD-schonendes sequenzielles Scanning pro Laufwerk.
- **Clients für jedes Gerät:**
  - **Eingebettete Web- & Smart-TV-PWA** (`apps/lhmc_web`) — direkt im Server-Binary eingebettet, inkl. Legacy-Bundle für ältere Smart-TV-Browser
  - **Desktop Hub (`lhmc-hub`)** — natives Fenster für Windows (WebView2) & Linux (WebKitGTK) mit `F11`-Vollbild & `--tv`-Modus
  - **Android & Android TV APK (`apps/lhmc_android`)** — universelle APK mit mDNS-Erkennung, Vollbild-Video & Download-Support
  - **LG webOS Smart-TV App (`.ipk`)** (`apps/lhmc_web/webos`) — eigene Kachel auf LG webOS 4.5 bis webOS 23+ mit voller D-Pad-Fernbedienungs-Steuerung ohne Mauszeiger

---

## Schnellstart

### Option 1: Vorgefertigte Downloads (empfohlen)

Lade das passende Paket für dein System aus den **[GitHub Releases](https://github.com/DaWasteh/LHMC-Local-Host-Media-Centre/releases)** herunter:

| Plattform | Datei | Start |
| --- | --- | --- |
| **Windows 10/11 (x64)** | `LHMC-Windows-x64.zip` | Entpacken, `lhmc.example.toml` nach `lhmc.toml` kopieren & **`Start.bat`** starten |
| **Linux (x64)** | `LHMC-Linux-x64.tar.gz` | Entpacken, `lhmc.toml` anlegen & `./start-lhmc.sh` oder `./lhmc-server` starten |
| **macOS Apple Silicon (arm64)** | `LHMC-macOS-arm64.tar.gz` | Entpacken & `./lhmc-core --config lhmc.toml` (oder `./lhmc-server`) starten |
| **Android / Android TV** | `LHMC-v0.0.6-android.apk` | Direkt installieren — findet deinen LHMC-Server per mDNS im WLAN automatisch |
| **LG webOS Smart-TV** | `com.lhmc.mediacentre_0.0.6_all.ipk` | Per [webOS Dev Manager / CLI](apps/lhmc_web/webos/INSTALL_LG_TV.md) installieren |

> **Optional für Transcoding / HLS / Thumbnail-Extraktion:** Installiere [`ffmpeg` & `ffprobe`](https://ffmpeg.org/) im System-`PATH` (z. B. unter Windows via `winget install Gyan.FFmpeg` oder Ubuntu via `sudo apt install ffmpeg`).

---

### Option 2: Aus dem Quellcode bauen

#### Voraussetzungen
- **Rust** (stable, Edition 2021)
- **Node.js 20+** (nur bei Änderungen an der Web-UI in `apps/lhmc_web`; gebaute Assets liegen bereits in `apps/lhmc_web/dist`)
- **Linux (Ubuntu/Debian):** `sudo apt install build-essential pkg-config libssl-dev libgtk-3-dev libwebkit2gtk-4.1-dev libsoup-3.0-dev libjavascriptcoregtk-4.1-dev libayatana-appindicator3-dev libxdo-dev ffmpeg`

#### Build & Tests
```powershell
# Alle Rust-Tests ausführen
cargo test --workspace

# Release-Binaries bauen (Tray-Server, Headless-CLI & Desktop-Hub)
cargo build --release -p lhmc-server -p lhmc-core -p lhmc-hub
```

#### Server starten (Windows)
- **Windows Tray- & Kontroll-App (empfohlen):** Doppelklick auf `Start.bat` (startet `lhmc-server.exe` mit Dashboard, Live-Logs, System-Tray-Logo & Autostart-Option).
- **Sauber beenden:** `Stop.bat` oder Rechtsklick auf das Tray-Symbol → *LHMC Server komplett beenden*.
- **Desktop Hub öffnen:** `Hub.bat` (oder direkt im Browser unter `http://localhost:8484`).

#### Server starten (Ubuntu / Linux)
```bash
# Einmalig bauen & Desktop-Starter einrichten
./scripts/linux/install-ubuntu.sh

# Headless-Server starten / stoppen
./scripts/linux/start-lhmc.sh
./scripts/linux/stop-lhmc.sh
```

#### Headless / CLI-Start (alle Plattformen)
```powershell
# Schnellstart mit CLI-Quellen:
cargo run --release -p lhmc-core -- --port 8484 --add-source "Filme=D:\Filme|movie|local_disk" --add-source "Anime=E:\Anime|anime|removable_usb"

# Oder per Konfigurationsdatei:
copy lhmc.example.toml lhmc.toml
cargo run --release -p lhmc-core -- --config lhmc.toml
```

---

## Konfiguration

Kopiere [lhmc.example.toml](lhmc.example.toml) nach `lhmc.toml` (wird von Git ignoriert) und trage deine lokalen Laufwerke, externen USB-Platten oder SMB/NAS-Freigaben als `[[sources]]`-Blöcke ein. Alle Quellen lassen sich außerdem jederzeit direkt über die Web-Oberfläche verwalten.

Für Zugriff von Smart-TVs, Smartphones oder Tablets im Heimnetz muss Port `8484/TCP` im privaten Netzwerk erlaubt sein (unter Windows z. B. per PowerShell als Administrator):
```powershell
New-NetFirewallRule -DisplayName "LHMC Media Server" -Direction Inbound -Protocol TCP -LocalPort 8484 -Action Allow -Profile Private
```

---

## Architektur & Projektstruktur

Die vollständige Architektur-Dokumentation (Codec-Aushandlungsmatrix, BLAKE3-Content-Hashing, SQLite WAL + FTS5-Schema & Roadmap) findest du in **[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)**.

```text
.
├── crates/
│   ├── lhmc-server/      # Native System-Tray- & Server-Kontroll-App (Dashboard, Live-Logs, QR, Autostart)
│   ├── lhmc-core/        # Axum HTTP/REST Media-Core Server, Metriken, Log-Store & eingebettete Web-UI
│   ├── lhmc-hub/         # Native Desktop-Client-App (WebView2 / WebKitGTK, TV- & Vollbild-Modus)
│   ├── lhmc-db/          # SQLite (WAL + FTS5), Migrationen, Profile, Watchlists, Franchises & Bücher
│   ├── lhmc-scanner/     # HDD-optimierter Multi-Drive-Scanner, Offline-Toleranz, Watcher & ffprobe
│   ├── lhmc-parser/      # Intelligenter Film-, Serien-, Anime-, Musik-, Buch- & RAW-Foto-Parser
│   ├── lhmc-transcode/   # Codec-Negotiator, Range-Streaming, GPU-HLS-Transcoding, Crop & Skip-Analyse
│   ├── lhmc-metadata/    # EPUB-Reader/Parser, Kamera-RAW-Previews, ID3-Audio-Tags, NFO & SSD-Cache
│   ├── lhmc-discovery/   # mDNS / DNS-SD (_lhmc._tcp.local.) & LAN-Pairing-Payloads
│   └── lhmc-hash/        # Schneller BLAKE3-Partial-Content-Fingerprinter
├── apps/
│   ├── lhmc_web/         # Eingebettete Web- & Smart-TV-PWA (TypeScript + Vite + Legacy Chrome 53 + webOS .ipk)
│   ├── lhmc_android/     # Universelle Android / Android TV App (WebView + mDNS Auto-Discovery)
│   └── lhmc_app/         # Flutter Universal-App (Experimentell / Phase 3–4, media_kit/libmpv)
├── scripts/linux/        # Ubuntu/Linux Install-, Start- & Stop-Skripte
└── docs/ARCHITECTURE.md  # Architektur-Blueprint & Datenbank-Design
```

### Wichtige REST-Endpunkte (v1)
- `GET  /api/v1/health` — Server-Status & Identität
- `GET  /api/v1/server/info` — LAN-URLs, mDNS-Status (`_lhmc._tcp.local.`) & QR-Pairing-URI
- `GET  /api/v1/sources` / `POST /api/v1/sources?scan_now=true` — Festplatten, USB-Laufwerke & NAS-Shares verwalten
- `POST /api/v1/scan` / `POST /api/v1/sources/{id}/scan` — Multi-Drive-Scan mit Offline-Laufwerks-Toleranz
- `GET  /api/v1/home` — Startseiten-Karussells (*Weiterschauen*, *Zuletzt hinzugefügt*, *Top-Bewertungen*, *Filme*, *Serien*, *Anime*, *Musik*, *Bücher*, *Fotos*)
- `GET  /api/v1/media?kind=anime&q=Frieren&min_rating=8.5` — Katalogfilter, Genres & FTS5-Volltextsuche
- `GET  /api/v1/media/{id}` — Details inkl. Staffeln, Episoden, Dateien, Sidecar-Untertitel, Fortschritt & Bewertung
- `PUT  /api/v1/progress/{content_hash}` / `POST /api/v1/sync/progress` — Sekundengenauer Cross-Device-Resume & Offline-Sync
- `PUT  /api/v1/media/{id}/rating` — Persönliche 1–10 Bewertung (0,5er-Schritte), Favorit, Notizen & Tags
- `PUT  /api/v1/media/{id}/preferences` — Bevorzugte Audio- & Untertitelsprache pro Serie/Anime

---

## Dokumentation, Sicherheit & Mitwirken

- [CHANGELOG.md](CHANGELOG.md) — Versionsverlauf & Release-Hinweise
- [CONTRIBUTING.md](CONTRIBUTING.md) — Entwicklung, Tests & Pull Requests
- [SECURITY.md](SECURITY.md) — Sicherheitsmodell & Melden von Schwachstellen
- [LG webOS TV Installationsanleitung](apps/lhmc_web/webos/INSTALL_LG_TV.md)
- [MIT-Lizenz](LICENSE)
