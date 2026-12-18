# LHMC als native TV-App (`.ipk`) auf LG webOS Fernsehern installieren

> **Warum als `.ipk`-App statt im LG-Webbrowser?**
> Im eingebauten **LG-Webbrowser** fängt LG die Pfeiltasten ab und bewegt damit einen Mauszeiger.
> Als installierte **`.ipk`-App** bekommt LHMC eine eigene Kachel im LG-Menü, läuft im Vollbild ohne Adressleiste und springt mit den Pfeiltasten (`◀ ▶ ▲ ▼`), `OK` und `Zurück` **direkt von Element zu Element ohne Mauszeiger** — genau wie Netflix.

## Paket erhalten oder selbst bauen
- **Fertiger Download:** `com.lhmc.mediacentre_0.0.6_all.ipk` aus den [GitHub Releases](https://github.com/DaWasteh/LHMC-Local-Host-Media-Centre/releases)
- **Selbst bauen (ohne Abhängigkeiten, nur Node.js):**
  ```powershell
  node apps/lhmc_web/webos/build-ipk.mjs
  ```
  *(Kompatibel mit **LG webOS 4.5+** bis **webOS 23+** — zieht sich alle UI-Updates automatisch vom lokalen LHMC-Server!)*

## Installation in 3 Minuten (per WLAN/LAN, kein Kabel zum PC nötig)

1. **Einmalig am LG-Fernseher:**
   - Im LG Content Store die kostenlose App **„Developer Mode“** installieren und öffnen.
   - Mit einem kostenlosen LG-Developer-Account anmelden → **Dev Mode Status: ON** → **Key Server: ON**.
   - Die angezeigte **TV-IP-Adresse** und **Passphrase** merken.

2. **Am PC (bequem per Oberfläche):**
   - Den kostenlosen **[webOS Dev Manager](https://github.com/webosbrew/dev-manager-desktop/releases)** starten.
   - Auf **„Add Device“** klicken → TV-IP + Passphrase eingeben → verbinden.
   - Auf **„Install“** klicken und `com.lhmc.mediacentre_0.0.6_all.ipk` auswählen → fertig!

3. **Firewall & Server-Adresse:**
   - Auf dem Server-PC muss Port **8484 (TCP)** im privaten Netzwerk erlaubt sein (z. B. Windows PowerShell als Administrator):
     ```powershell
     New-NetFirewallRule -DisplayName "LHMC Media Server" -Direction Inbound -Protocol TCP -LocalPort 8484 -Action Allow -Profile Private
     ```
   - Beim ersten Start am Fernseher über **„⚙ Server-Adresse ändern“** die LAN-IP deines LHMC-Servers eintragen (z. B. `http://192.168.1.100:8484`). Die Adresse wird dauerhaft gespeichert.

## Alternative: per LG webOS CLI (`@webos-tools/cli`)

```powershell
npm install -g @webos-tools/cli
```

1. **Fernseher einmalig einrichten** (IP aus der Developer-Mode-App):
   ```powershell
   ares-setup-device -a wohnzimmer -i "host=192.168.1.XXX" -i "port=9922" -i "username=prisoner"
   ares-novacom --device wohnzimmer --getkey
   ```
   Bei `--getkey` die **Passphrase** aus der Developer-Mode-App am Fernseher eingeben.

2. **Verbindung testen:**
   ```powershell
   ares-device --device wohnzimmer --system-info
   ```

3. **App bauen, installieren & starten** — Doppelklick auf **`Install-TV.bat`** in diesem Ordner (Windows) oder manuell:
   ```powershell
   ares-install --device wohnzimmer dist\com.lhmc.mediacentre_0.0.6_all.ipk
   ares-launch --device wohnzimmer com.lhmc.mediacentre
   ```

> **Hinweis:** Die LG Developer-Mode-Sitzung läuft nach einer gewissen Zeit ab (die Restzeit steht in der Developer-Mode-App) und muss dort über **„Extend“** verlängert werden — sonst entfernt der TV die Sideload-App automatisch.
