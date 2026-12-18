# Mitwirken an LHMC

Vielen Dank für dein Interesse an **LHMC – Local Host Media Centre**! Beiträge, Fehlerberichte, Hardware-/TV-Tests und Pull Requests sind herzlich willkommen.

## Lokale Entwicklungsumgebung

### Voraussetzungen
- **Rust** (aktuelles `stable` via [rustup](https://rustup.rs/))
- **Node.js 20+** & `npm` (für die eingebettete Web- & Smart-TV-UI in `apps/lhmc_web`)
- **FFmpeg / ffprobe** im `PATH` (optional für lokale Transcoding-/Analyse-Tests)
- **Java 17+ & Android SDK** (nur für Änderungen an `apps/lhmc_android`)
- **Linux (Ubuntu/Debian):**
  ```bash
  sudo apt-get install -y \
    build-essential pkg-config libssl-dev \
    libgtk-3-dev libwebkit2gtk-4.1-dev libsoup-3.0-dev libjavascriptcoregtk-4.1-dev \
    libayatana-appindicator3-dev libxdo-dev ffmpeg
  ```

## Qualitätsprüfungen vor einem Pull Request

Bitte stelle sicher, dass alle relevanten Prüfungen lokal grün sind:

```bash
# 1. Web-UI bauen (falls apps/lhmc_web geändert wurde; wird in lhmc-core eingebettet)
cd apps/lhmc_web && npm ci && npm run build && cd ../..

# 2. Rust Linter & Tests
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 3. Optional: LG webOS .ipk-Paket prüfen
node apps/lhmc_web/webos/build-ipk.mjs

# 4. Optional: Android APK prüfen
cd apps/lhmc_android && ./gradlew assembleRelease --no-daemon
```

## Richtlinien

- **100 % Lokal-First:** Keine erzwungenen Cloud-Konten, keine Telemetrie, kein externes Tracking.
- **Keine persönlichen Daten committen:** Lokale Konfigurationen (`lhmc.toml`, `lhmc.local-pc.toml`), Datenbanken (`data/`) und private IP-Adressen gehören nicht ins Repository.
- **Versions-Synchronisation:** Bei Release-Versionen werden die Versionsnummern in `Cargo.toml`, `apps/lhmc_web/package.json`, `apps/lhmc_web/webos/appinfo.json`, `apps/lhmc_android/app/build.gradle.kts`, `apps/lhmc_app/pubspec.yaml`, `README.md` und `CHANGELOG.md` synchron gehalten (wird automatisch durch CI geprüft).
- **Lizenz:** Mit dem Einreichen eines Pull Requests erklärst du dich damit einverstanden, dass dein Beitrag unter der [MIT-Lizenz](LICENSE) veröffentlicht wird.
