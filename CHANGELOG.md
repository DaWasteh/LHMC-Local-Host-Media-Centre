# Changelog

Alle wesentlichen Änderungen an **LHMC – Local Host Media Centre** werden in dieser Datei dokumentiert.

Das Format orientiert sich an [Keep a Changelog](https://keepachangelog.com/de/1.1.0/).

## [0.0.6] - 2026-12-19

### Geändert & Bereinigt (Fallow Code-Qualitäts- & Komplexitäts-Audit)
- **Dead-Code-Bereinigung (0 ungenutzte Exports / Dateien):**
  - Ungenutzte Exports (`getParentToken` in `apps/lhmc_web/src/api.ts`, `VideoAspectMode` & `AudioQueueItem` in `apps/lhmc_web/src/player.ts`) auf modul-intern umgestellt.
  - `build:webos`-Skript (`node webos/build-ipk.mjs`) in `apps/lhmc_web/package.json` registriert.
- **Code-Duplikation vollständig eliminiert (10 Clone-Gruppen / 281 Zeilen → 0,0 %):**
  - Gemeinsame räumliche Fokus-Helfer (`findBestGeometricFocusTarget`, `stepLinearFocusRibbon`, `SpatialDirection`) zwischen `spatial.ts` und `player.ts` geteilt.
  - Gemeinsame Episodenzeilen-, Rating-Filter-, Watchlist-Badge- und Musik-Tag-Helfer zwischen `main.ts` und `franchise_ui.ts` extrahiert.
- **Komplexitäts-Hotspots modularisiert (Fallow Health Score 87 A → 90 A; Complexity-Abzug 2,4 → 0,0):**
  - Große monolithische Funktionen in `main.ts` (`renderDetailModal`, `renderSourcesDashboard`, `mountShell`, `renderCatalogView`, `renderHomeView`, `refreshCurrentView`), `player.ts` (`wireVideoEvents`, `moveVideoOsdFocus`, `playVideo`, `wireAudioEvents`, `constructor`), `spatial.ts` (`initSpatialNavigation`), `accounts_ui.ts` (`openAccountModal`), `franchise_ui.ts` (`renderFranchiseDetail`, `renderBookGroupModal`, `renderPlaylistsTab`), `epub_reader.ts` (`openEpubReader`) und `az_rail.ts` (`mountAzRail`) in klare, gut wartbare Hilfsfunktionen zerlegt (max. kognitive Komplexität von 167 auf 28 gesenkt).

## [0.0.5] - 2026-12-18

### Hinzugefügt
- **Native Server-Tray- & Kontroll-App (`crates/lhmc-server`):**
  - Eigenständige Desktop-App (`lhmc-server`) mit System-Tray-Symbol inkl. Status-Badge (Online, Scannt, Gestoppt, Fehler) ohne offenes Terminal-Fenster.
  - Interaktives Kontrollzentrum mit Dark/Light-Theme, Live-Bibliotheksstatistiken, Quellen-Scan-Steuerung, aktiven Clients, HTTP-Metriken, GPU-Hardware-Status, aktiven HLS-Sessions, QR-Pairing-Code und Diagnose-Übersicht.
  - Integrierter Live-Log-Viewer (`lhmc_core::log_store`) mit Ringpuffer, Level-/Textfilter, rotierendem Logfile (`data/logs/lhmc-server.log`) und Zwischenablage-Export.
  - Optionaler OS-Autostart (Windows Registry / Linux XDG) mit automatischer Pfad-Aktualisierung beim Verschieben des Programmordners.
  - Single-Instance-Schutz unter Windows (erneutes Starten bringt das bestehende Fenster in den Vordergrund; `lhmc-server --quit` beendet sauber).
- **Wiederverwendbare `lhmc_core`-Bibliothek:** Server-Lifecycle (`start_server`, `RunningServer`, `run_headless`), Live-Metriken (`metrics`) und zentraler Tracing-Ringpuffer (`log_store`).
- **Öffentliche GitHub-Release-Infrastruktur:**
  - Automatisierte CI-Pipeline (`.github/workflows/ci.yml`) für Rust (Windows, Linux, macOS), Web-UI, LG webOS `.ipk` und Android `.apk` sowie Versions- & Metadaten-Sync.
  - Automatische Multi-Plattform-Releases (`.github/workflows/release.yml`) inkl. `SHA256SUMS.txt` sowie RustSec `cargo-audit`-Workflow (`.github/workflows/security.yml`).
  - `CHANGELOG.md`, `CONTRIBUTING.md`, `SECURITY.md` und `.gitattributes`.

### Geändert
- `Start.bat`, `Stop.bat`, `Hub.bat` und `scripts/linux/start-lhmc.sh` unterstützen sowohl Entwicklungsumgebungen (`target/release/...`) als auch entpackte Release-Archive sowie `lhmc.toml` als Standard-Konfiguration.
- Windows-Subprozessaufrufe von `ffmpeg`/`ffprobe` verwenden `CREATE_NO_WINDOW` (`0x0800_0000`), damit beim Transcodieren, Analysieren und Extrahieren von Untertiteln keine Konsolenfenster aufblitzen.
- Alle Clients (Web-UI, Desktop Hub, Android APK, LG webOS IPK, Flutter) wurden für die öffentliche Veröffentlichung auf generische LAN-Defaults (`127.0.0.1:8484` / `192.168.1.100:8484` + mDNS Auto-Discovery) bereinigt.
- Alle Workspace-Crates wurden auf `clippy`-Warnungsfreiheit und Cross-Platform-Builds (Windows, Linux, macOS) optimiert.

## [0.0.4] - 2026-12-14

### Hinzugefügt
- Spotify-ähnlicher Musik-Player mit Alben-, Künstler- & Playlist-Ansicht, Queue, Shuffle/Repeat, ID3-Cover-Einbettung und Browser-MediaSession-Integration.
- Automatische Erkennung und Ausblendung von schwarzen Balken (**Auto Black-Bar Crop**) via FFmpeg `cropdetect`.
- Automatische **Skip Intro / Recap / Outro / Credits**-Erkennung über eingebettete Kapitel und episodenübergreifendes Audio-Fingerprinting.
- Genre-Katalogfilter und rechte A–Z-Schnellnavigationsleiste (`az_rail`).

### Behoben
- Wiedergabe-, Untertitel- und Layout-Verbesserungen für LG webOS Smart-TVs und Android-Geräte.

## [0.0.3] - 2026-12-13

### Hinzugefügt
- **LHMC Desktop Hub (`crates/lhmc-hub`):** Native Desktop-Client-App auf Basis von `tao` + `wry` (Windows WebView2 & Linux WebKitGTK) mit `F11`-Vollbild und `--tv`-Modus.
- **Universelle Android / Android TV App (`apps/lhmc_android`):** Native WebView-Wrapper-App mit mDNS-Auto-Discovery, Edge-to-Edge-Insets, Vollbild-Video und Downloads.
- Ubuntu/Linux-Installations- und Startskripte (`scripts/linux/`).
- MIT-Lizenz (`LICENSE`).

## [0.0.2] - 2026-12-12

### Hinzugefügt
- Kompatibilität für ältere LG webOS 4.5 Fernseher (Chrome 53) via `@vitejs/plugin-legacy` + `nomodule`-Bundle.
- Eigenständiger LG webOS `.ipk`-Packager (`apps/lhmc_web/webos/build-ipk.mjs`) & TV-Launcher mit D-Pad-Navigation.

## [0.0.1] - 2026-12-12

### Hinzugefügt
- Erstes lauffähiges Fundament des Rust Media-Core-Servers (`lhmc-core`, `lhmc-db`, `lhmc-scanner`, `lhmc-parser`, `lhmc-hash`, `lhmc-discovery`, `lhmc-metadata`, `lhmc-transcode`).
- SQLite-Datenbank mit WAL-Modus, FTS5-Volltextsuche, Multi-Profilen, Watchlists, Jugendschutz, Offline-Laufwerks-Toleranz und Cross-Device-Fortschrittssynchronisation.
- Eingebettete Web-/TV-PWA (`apps/lhmc_web`) inkl. EPUB-Reader, Kamera-RAW-Galerie, Video-Player und Heimnetz-Kopplung.
