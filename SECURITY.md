# Sicherheitsrichtlinie (Security Policy)

## Sicherheitsmodell von LHMC

**LHMC – Local Host Media Centre** ist für den Betrieb im **vertrauenswürdigen lokalen Heimnetz (LAN / privates WLAN)** konzipiert — nicht als ungeschützt direkt ins öffentliche Internet exponierter Dienst.

Eingebaute Sicherheitsmaßnahmen umfassen:
- **Keine Cloud-Konten & keine Telemetrie:** Alle Mediendaten, Profile und Fortschritte bleiben lokal in `./data/lhmc.db`.
- **Path-Traversal-Schutz:** Strikte Allowlists für HLS-Segmente/Dateinamen sowie Validierung von Dateizugriffen auf registrierte Datenbank-IDs.
- **SSRF-Schutz:** Der optionale Metadaten-/Artwork-Fetcher nutzt eine Host-Allowlist und blockiert private/lokale IP-Bereiche.
- **EPUB-XSS-Sanitizing:** HTML-Kapitel von E-Books werden vor der Darstellung im Reader bereinigt.
- **Eltern-PIN-Schutz:** Serverseitiges Brute-Force-Rate-Limiting mit exponentiellem Backoff sowie zeitlich begrenzten Parent-Sessions.

> **Empfehlung:** Wenn du von unterwegs auf deinen LHMC-Server zugreifen möchtest, nutze ein VPN in dein Heimnetz (z. B. WireGuard oder Tailscale) statt Port `8484` direkt ins Internet freizugeben.

## Unterstützte Versionen

Sicherheitskorrekturen werden für die jeweils neueste veröffentlichte Version auf dem `main`-Branch bereitgestellt.

## Schwachstelle melden

Bitte melde Sicherheitslücken **nicht** über ein öffentliches GitHub-Issue, sondern vertraulich über **GitHub Security Advisories** („Report a vulnerability“ im Reiter *Security* dieses Repositories).

Bitte gib nach Möglichkeit an:
- Betroffene Komponente (z. B. `lhmc-core`, `lhmc-server`, `lhmc_web`, `lhmc_android`)
- Schritte zur Reproduktion oder Proof-of-Concept
- Mögliche Auswirkung
