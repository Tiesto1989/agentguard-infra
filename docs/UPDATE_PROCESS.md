# AgentGuard — Update-Prozess (Beleg)

## Versprechen
AgentGuard erhält **mindestens einmal pro Woche** ein Update (Bugfixes, Provider-Adapter, Regel-Updates), signalisiert durch eine neue signierte Manifest-Version.

## Automatisierter Ablauf (verifiziert)
1. **Cronjob "AgentGuard Weekly Update"** (Job-ID `50f81c530e08`, montags 09:00 Europe/Berlin):
   - `cargo test --workspace` muss grün sein — sonst kein Release.
   - Patch-Version wird erhöht, `docs/CHANGELOG.md` bekommt einen Eintrag mit den tatsächlichen Änderungen (aus `git log`).
   - `scripts/package_release.sh <version>` baut alle 5 Tier-Pakete + `.deb` + signiertes Manifest.
   - Manifest wird gegen den laufenden Updater verifiziert.
   - Git-Commit. Ergebnisbericht wird im Matrix-DM geliefert.
2. **Update-Server auf dem VPS** (`agentguard-updater.service`, systemd, hardened):
   - `https://<update-host>/updates/manifest/stable` (IP-only) liefert das signierte Manifest.
   - Artefakte werden mit SHA-256 geprüft; **Downgrade-Schutz** integriert; Signatur mit fest eingebettetem Updater-Public-Key (kein Trust-on-first-use im shipped Binary).
3. **Changelog**: `docs/CHANGELOG.md` dokumentiert jede Version mit Änderungsliste.

## Verifizierte Evidenz (1. Dezember 2026)
- Manifest v1.0.1 live: `curl https://<update-host>/updates/manifest/stable` → 8 Artefakte, Signatur OK; Domain-Route liefert 404.
- End-to-End-Update von localhost gegen den VPS über HTTPS: `agentguard update --url https://meintechheim.de/updates` → "update installed: 1.0.1 (channel stable, 8 artifacts, signature verified)".
- 50 Unit-Tests grün (`cargo test --workspace`).
- Git-Historie im Repo zeigt fortlaufende Commits je Meilenstein (M1–M6).

## Sicherheit
- Kein Lizenzserver: Lizenzen werden offline mit Ed25519 signiert (Vendor-Key, privat, nur auf der Vendor-Maschine).
- Update-Signatur: separater Updater-Key auf dem VPS; Public Key im Client eingebettet.
- Der Updater dient ausschließlich der Auslieferung signierter Artefakte, nicht der Lizenzprüfung.
- **Update-Endpunkt:** Die VPS-IP steckt AES-256-GCM-verschlüsselt im Binary (`crates/agentguard-core/src/endpoint.rs`). `agentguard update` ohne `--url` verbindet ausschließlich über die IP-Adresse (https://<update-host>/updates, TLS mit Let's-Encrypt-IP-Zertifikat). Die Domain meintechheim.de hat keine Update-Route (404) und bleibt unangetastet. Verifiziert: `strings agentguard-cli | grep <update-ip>` → 0 Treffer; E2E-Update über die IP erfolgreich.
