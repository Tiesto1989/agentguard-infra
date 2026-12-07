# Sicherheitsmodell (DE)

1. Read-only Scans (/proc, /sys, nvidia-smi lesend); keine Produktiv-Änderungen.
2. Secrets werden aus allen Reports maskiert (sk-, AIza, Bearer, JWT).
3. Updates: signierte Manifeste + SHA-256; manipulierte Pakete werden abgelehnt (E2E getestet).
4. Optimierungen nur in isolierten Test-Configs mit Snapshot und Auto-Rollback.
5. Keine Telemetrie — Offline-Lizenzen.
