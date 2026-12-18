# LHMC – Local Host Media Centre: Architektur-Blueprint

Dieses Dokument beschreibt die verbindliche Systemarchitektur, Stack-Entscheidungen, Playback-Aushandlung, Datenbankmodellierung und den 5-Phasen-Implementierungsplan für **LHMC**.

---

## 1. Cross-Platform-Tech-Stack-Entscheidung

### Vergleich der zwei führenden Architekturen

| Bewertungskriterium | Option A: **Rust Media-Core + Flutter Universal App (`media_kit`/`libmpv`) + Thin Web/TV PWA** | Option B: **TypeScript/React Monorepo (Tauri Desktop + React Native / `react-native-tvos` + Web PWA) + Backend-Core** |
|---|---|---|
| **Codebasis & Wartbarkeit** | **1 Rust-Core** (Server + teilbare Parser/Hash/Sync-Crates) + **1 Flutter-App** für 6 native Plattformen + **1 schlanke Preact/TS-PWA** (~200 KB) für Smart-TV-Browser, eingebettet in das Core-Binary. | React DOM (Web/Tauri) und React Native (Mobile/TV) teilen Logik, aber **nicht** Layout/UI-Primitives — faktisch 2+ UI-Layer plus native Video-Bridges pro Plattform. |
| **`.mkv`, 10-Bit HEVC/AV1 & `.ass`/`.ssa` Anime-Untertitel** | **Exzellent (Direct Play First).** `media_kit` bindet `libmpv` + `libass` + `FFmpeg` nativ auf Windows, macOS, Linux, Android, Android TV und iOS ein. Komplexe Anime-`.ass`-Typografie, Positionierung, Karaoke und eingebettete MKV-Fonts laufen pixelgenau ohne Transcoding. Im Browser/TV-PWA übernimmt `JASSUB` (WASM-`libass`) + HLS-Remux. | **Kritische Schwachstelle.** Tauri nutzt OS-WebViews (WebView2/WebKit/WebKitGTK), die kein natives `.mkv`/`.ass` oder AC3/DTS/TrueHD können. React Native nutzt `AVPlayer` (iOS/tvOS: kein MKV, kein ASS) und `ExoPlayer` (Android: kaputtes/stark eingeschränktes ASS-Styling). Für echtes `libmpv` müssten eigene C++/JNI/Metal-Video-Bridges gepflegt werden. |
| **Smart-TV & Fernbedienung (D-Pad 10-Foot-UI)** | **Sehr stark.** Flutter bietet nativen `FocusTraversalGroup`/`Shortcuts`/`Actions`-D-Pad-Fokus mit 60/120 FPS auf Android TV / Google TV. Für LG webOS & Samsung Tizen läuft die leichtgewichtige Preact-PWA mit `@noriginmedia/norigin-spatial-navigation` flüssig auch auf 1,5-GB-TV-CPUs (statt schwerem Flutter-Web-CanvasKit). **Ehrliche Einschränkung:** Flutter hat keinen offiziell stabilen `tvOS`-Support → für Apple TV später optional eine dünne native SwiftUI-Shell (`KSPlayer`/`MPVKit`) gegen dieselbe LHMC-REST/WS-API. | **`react-native-tvos`** bietet guten Support für Android TV **und** Apple TV (`tvOS`), krankt auf Apple TV jedoch weiterhin am fehlenden nativen MKV/ASS-Player (AVPlayer erzwingt Server-Remux/Subtitle-Burn-in oder eigene `MPVKit`-Bridge). |
| **iOS / iPadOS Deployment** | Benötigt wie jede native iOS-App macOS + Xcode zum Signieren (Apple Developer Account, TestFlight oder AltStore/SideStore). `media_kit_libs_ios_video` liefert `libmpv`/`libass` als fertige Frameworks (App-Store-fähig bei LGPL-Dynamic-Linking wie Infuse/Outplayer). **Sofort-Fallback ohne Xcode:** Die eingebettete Web-PWA läuft direkt in iOS Safari ("Zum Home-Bildschirm") über HLS + `JASSUB`. | Identische Xcode-/Signierungs-Pflicht für native Builds, aber **schlechtere** Playback-Engine auf iOS (AVPlayer erzwingt Server-Remuxing für jede `.mkv`-Datei und verliert native ASS-Fähigkeiten). |
| **Offline-Modus & lokale Ordner auf Endgeräten** | **Hervorragend.** Flutter greift direkt auf lokale Geräteordner zu; `lhmc-parser`, `lhmc-hash` und die Sync-Logik können per `flutter_rust_bridge` direkt als native Rust-Library eingebettet werden — 100 % identische File-Hashes und Parser-Regeln auf Server, PC und Smartphone. | Lokaler Desktop-Zugriff über Tauri gut; auf Mobile erfordert lokales Dateisystem-Scanning + schnelles Hashing zusätzliche native Module. |
| **Server-Performance & Deployment (Windows/NAS/Docker)** | **Rust Media-Core (`axum` + `tokio` + `rusqlite` bundled):** 1 statisches Binary, ~25–50 MB RAM im Leerlauf, keine GC-Pausen während 4K-Remux + 50.000-Dateien-Scan, null externe Runtime-Abhängigkeiten. | Node/TS-Backend verbraucht deutlich mehr RAM und liefert schwächere I/O- & Hash-Performance (wobei man auch dort ein Rust/Go-Backend wählen würde). |

### Verbindliche Entscheidung: **Option A**

Wir legen uns eindeutig auf **Option A** fest:
1. **Media-Core-Server in Rust** (`crates/*`): Einzelnes, extrem schnelles Binary für Windows, macOS, Linux und Docker/NAS. Beinhaltet SQLite (WAL + FTS5), Multi-Festplatten-Scanner, File-Watcher, mDNS-Discovery, Byte-Range-Streaming, FFmpeg-Remux/Transcode-Pipeline und liefert die Web/TV-PWA direkt mit aus.
2. **Universal Native App in Flutter (`apps/lhmc_app`)** mit `media_kit` (`libmpv` + `libass`): Eine gemeinsame 60/120-Hz-Codebasis für **Windows, macOS, Linux, Android, Android TV / Google TV und iOS/iPadOS** mit adaptiver Oberfläche (Desktop, Touch, 10-Foot-TV) und nativem Offline-Modus.
3. **Eingebettete Thin Web/Smart-TV PWA (`apps/lhmc_web`)** in TypeScript + Preact + `hls.js` + `JASSUB`: Speziell optimiert für **LG webOS, Samsung Tizen und alle Webbrowser** (inkl. iOS Safari ohne Sideloading) mit voller D-Pad-Fernbedienungs-Steuerung.
4. **Optionaler Ausbau (Phase 5+):** Schlanke native SwiftUI-App für **Apple TV (`tvOS`)** auf Basis von `KSPlayer`/`MPVKit`, die dieselbe OpenAPI/REST- & WebSocket-Schnittstelle nutzt.

---

## 2. Playback- & Codec-Aushandlungsmatrix

Vor jedem Start sendet der Client sein **Capability Profile** an `POST /api/v1/playback/session` (Container, Video-Codecs inkl. Max-Bit-Tiefe/Profil/Auflösung, Audio-Codecs, maximale Audiokanäle, native Untertitelformate, Hardware-HDR-Support). Der Media-Core gleicht dieses Profil gegen die via `ffprobe` ermittelten Streams der Datei ab und wählt strikt nach dem Prinzip **Direct Play First → Direct Stream (Remux) → Hardware-Transcode**:

| Stufe | Modus | Wann gewählt? | Video | Audio | Untertitel (`.ass`/`.srt`/`.pgs`) | CPU/GPU-Last |
|---|---|---|---|---|---|---|
| **1** | **Direct Play** | Client unterstützt Container (`.mkv`/`.mp4`) **UND** Video-Codec (inkl. 10-Bit HEVC/AV1) **UND** Audio-Codec **UND** Untertitelformat nativ (z. B. Flutter + `libmpv` auf PC, Android, Android TV, iOS). | Unverändert (`HTTP Range` 206 Byte-Stream) | Unverändert (alle Spuren direkt wählbar) | Direkt im Container / Sidecar durch `libass` / `libmpv` gerendert | **~0 %** (reines Disk/Network I/O) |
| **2a** | **Direct Stream (Container-Remux)** | Video-Codec passt (z. B. H.264 / HEVC im `.mkv`), aber Container wird vom Client nicht akzeptiert (z. B. iOS Safari, webOS/Tizen Browser) oder Audio muss zu AAC/Opus gewandelt werden. | `-c:v copy` (verlustfrei, kein Re-Encode) → `fMP4` / `HLS` | `-c:a copy` falls kompatibel, sonst schnelles `-c:a aac` (nur Audio-Transcode) | **`.ass`/`.ssa`:** Extraktion als Stream + Client-Rendering via **`JASSUB` (WASM `libass`)** + mitgelieferte MKV-Font-Attachments!<br>**`.srt`:** Live-Konvertierung zu WebVTT. | **< 3 % CPU** (keine Video-Neuencodierung!) |
| **2b** | **Hardware-Transcode (Video)** | Client kann Video-Codec/Bit-Tiefe nicht dekodieren (z. B. 10-Bit Hi10P H.264, AV1 auf älterem Smart-TV, Bandbreiten-Limit) **oder** Bitmap-Untertitel (PGS/VobSub) müssen eingebrannt werden. | Hardware-Encoder-Kaskade:<br>• Windows/Linux NVIDIA: `h264_nvenc` / `hevc_nvenc`<br>• Intel: `h264_qsv` / `hevc_qsv`<br>• Linux AMD/Intel: `h264_vaapi`<br>• Windows AMD: `h264_amf`<br>• macOS: `h264_videotoolbox`<br>• Fallback: `libx264 -preset veryfast` | `-c:a aac -ac 2` (oder 5.1 falls unterstützt) | Text/ASS weiterhin bevorzugt über `JASSUB` (spart Burn-in!); nur falls Client kein WASM kann oder PGS/VobSub aktiv → FFmpeg `ass`/`overlay`-Filter Burn-in. | **Niedrig (GPU)** / Mittel (Software-Fallback) |

### Aushandlungs-Algorithmus (Pseudocode)
```text
decide_playback_plan(file_probe, client_caps, selected_audio, selected_sub):
  video_ok = file_probe.video_codec in client_caps.video_codecs
             && file_probe.bit_depth <= client_caps.max_bit_depth(video_codec)
  audio_ok = selected_audio.codec in client_caps.audio_codecs
  container_ok = file_probe.container in client_caps.containers
  sub_needs_burnin = selected_sub != None
                     && selected_sub.format not in client_caps.native_subs
                     && !(selected_sub.is_ass && client_caps.supports_jassub)
                     && !(selected_sub.is_text && client_caps.supports_webvtt)

  if container_ok && video_ok && audio_ok && !sub_needs_burnin:
      return DirectPlay(url="/api/v1/stream/{file_id}")
  if video_ok && !sub_needs_burnin:
      return DirectStreamRemux(video="copy", audio=(audio_ok ? "copy" : "aac"),
                               sub_mode=jassub_or_vtt, format="hls-fmp4")
  return HardwareTranscode(encoder=detect_best_hw_encoder(),
                           audio=(audio_ok ? "copy" : "aac"),
                           burn_in=sub_needs_burnin, format="hls-fmp4")
```

---

## 3. Datenbank-Schema & Offline-Sync-Strategie

Das vollständige produktive SQLite-Schema liegt in [0001_initial.sql](../crates/lhmc-db/migrations/0001_initial.sql).

### Kernentscheidungen im Datenmodell
1. **Content-Fingerprint (`content_hash`) statt fragiler Dateipfade:**
   - Berechnet als `BLAKE3(file_size_u64_le || first_64KiB || middle_64KiB || last_64KiB)`.
   - Dauert selbst bei einer 40-GB-4K-MKV unter **2 Millisekunden** und ist auf Windows, Linux, macOS, Android und iOS bit-identisch.
   - `watch_progress` verknüpft primär über `content_hash`: Verschiebt der Nutzer eine Serie auf eine neue Festplatte oder lädt Episoden auf das Handy für eine Flugreise herunter, bleibt der exakte Fortschritt erhalten und synchronisiert sich automatisch zurück.
2. **Laufwerks-Toleranz (Offline-Quellen):**
   - Vor dem Scannen einer `storage_source` prüft der Scanner, ob `root_path` erreichbar/gemountet ist.
   - Ist eine externe USB-Festplatte abgesteckt oder das NAS im Standby, wird `storage_sources.is_online = 0` und `media_files.availability = 'offline'` gesetzt. **Keine einzige Bewertung, kein Fortschritt und kein Metadaten-Eintrag wird gelöscht.**
3. **Cross-Device Offline-Sync (LWW + Monotonic `sync_version`):**
   - Jeder Client sendet offline geänderte `watch_progress`-Datensätze per `POST /api/v1/sync/progress` mit seinem `client_updated_at_ms` (UTC-Millisekunden).
   - Regel bei Konflikten: Der Eintrag mit dem neueren `client_updated_at_ms` gewinnt (bei Gleichstand gewinnt der höhere `position_ms` bzw. `completed = 1`), und der Server vergibt eine monoton steigende `sync_version`, sodass alle anderen Geräte beim nächsten Pull (`?since_version=N`) nur das Delta abrufen.

---

## 4. Monorepo-Struktur & 5-Phasen-Roadmap

### Vollständiger Verzeichnisbaum
```text
lhmc/
├── Cargo.toml                          # Rust Workspace Root
├── lhmc.example.toml                   # Beispielkonfiguration für den Core-Server
├── docs/
│   └── ARCHITECTURE.md                 # Dieses Architektur-Dokument
├── crates/                             # Rust Media-Core & teilbare System-Bibliotheken
│   ├── lhmc-parser/                    # Intelligenter Film-, Serien- & Anime-Parser + Sidecar-Erkennung
│   ├── lhmc-hash/                      # Schneller BLAKE3-Partial-Content-Fingerprinter
│   ├── lhmc-db/                        # SQLite (WAL + FTS5), Migrationen & Repository-Layer
│   │   └── migrations/
│   │       └── 0001_initial.sql
│   ├── lhmc-scanner/                   # Multi-Drive/UNC-Scanner, Offline-Toleranz, Watcher, ffprobe-Hook
│   ├── lhmc-discovery/                 # mDNS/DNS-SD (_lhmc._tcp.local.) & QR/IP-Pairing-Payloads
│   ├── lhmc-transcode/                 # [Phase 2] Playback-Negotiator, Range-Streaming, FFmpeg Remux/HW-HLS
│   ├── lhmc-metadata/                  # [Phase 2] NFO-Parser, Thumbnail/Kapitel-Extraktion, optionaler Cache
│   └── lhmc-core/                      # Ausführbarer Media-Core-Server (Axum HTTP/WS API + CLI)
├── apps/
│   ├── lhmc_app/                       # [Phase 3/4] Flutter Universal-App (Win/Mac/Linux/Android/TV/iOS + media_kit)
│   ├── lhmc_web/                       # [Phase 3/5] Thin Preact/TS Smart-TV & Browser PWA (hls.js + JASSUB)
│   └── lhmc_tvos/                      # [Phase 5 Optional] Dünne native SwiftUI-tvOS-Shell (KSPlayer)
└── deploy/
    ├── docker/                         # [Phase 5] Multi-Arch Dockerfile (amd64/arm64 + VAAPI/NVENC)
    └── systemd/                        # [Phase 5] Linux Service & Windows Tray Launcher
```

### 5 einzeln testbare Implementierungsphasen

| Phase | Umfang & Deliverables | Akzeptanztest / Verifikation |
|---|---|---|
| **Phase 1 *(aktuell umgesetzt)*** | **Core-Fundament:** Rust-Workspace, SQLite-Schema + FTS5, Film/Serien/Anime-Parser, BLAKE3-Fingerprinter, Multi-Festplatten-Scanner mit Offline-Toleranz & Live-File-Watcher, mDNS-Auto-Discovery, REST-API v1 (`/health`, `/sources`, `/scan`, `/media`, `/home`, `/progress`, `/sync/progress`, `/rating`, `/preferences`). | `cargo test --workspace` grün + Live-Start von `lhmc-core`, Scan gemischter Film/Serien/Anime-Ordner, Offline-Test beim Entfernen einer Quelle, mDNS-Advertisement & Cross-Device-Progress-Sync per HTTP verifiziert. |
| **Phase 2** | **Universal Playback & Media Pipeline:** `ffprobe`-Tiefenanalyse (Codecs, HDR, Spuren, Kapitel), HTTP-Range-Direct-Play-Endpunkt, Codec-Negotiator, On-the-fly FFmpeg-Remux (`mkv → fMP4/HLS`), Hardware-Encoder-Erkennung (NVENC/QSV/VAAPI/AMF/VideoToolbox), `JASSUB`-ASS/Font-Extraktion, Thumbnail- & NFO/Artwork-Pipeline. | Direct-Play-Range-Stream + Live-HLS-Remux einer 10-Bit-HEVC-MKV mit mehreren Tonspuren & `.ass`-Untertiteln automatisiert getestet. |
| **Phase 3** | **Netflix-Grade OLED UI (Flutter + Embedded Web/TV PWA):** Tiefschwarzes OLED-Theme, Hero-Banner, horizontale Karussells (*Weiterschauen*, *Zuletzt hinzugefügt*, *Top-Bewertungen*), Bibliotheksansichten (*Start*, *Serien*, *Filme*, *Anime*, *Quellen*), Bewertungs- & Tag-UI, mDNS-Server-Discovery & QR-Kopplung. | Live-UI-Start auf Windows/Desktop & im Browser, visuelle Verifikation aller Ansichten, D-Pad-Fokus-Navigation & Live-WebSocket-Updates. |
| **Phase 4** | **Native Universal Player & Cross-Device Sync:** Integration von `media_kit` (`libmpv`/`libass`) in Flutter, Touch-Gesten (Mobile), Tastatur-Shortcuts (Desktop), D-Pad-HUD (Android TV), Auto-Next-Episode, Per-Serie Audio/Sub-Automatik, Echtzeit-Sync via WebSocket + lokaler Offline-Download & Offline-Ordner-Scanner. | Pause auf Desktop → sekundengenauer Resume auf Mobile/Web; Offline-Wiedergabe → automatische Re-Synchronisation bei WLAN-Rückkehr. |
| **Phase 5** | **Smart-TV-Feinschliff, Packaging & NAS-Deployment:** LG webOS & Samsung Tizen Performance-Tuning (`JASSUB`-Worker), Docker-Images (x86_64/arm64 mit Hardware-Pass-Through), Windows/macOS/Linux-Installer, Android-APK / iOS-IPA-Build-Pipelines, optionaler Metadaten-Fetcher mit lokalem Offline-Cache. | End-to-End-Verifikation im Docker-Container + Smart-TV-Browser-Test + Release-Build-Checks. |
