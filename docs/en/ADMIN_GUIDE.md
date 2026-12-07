# AgentGuard Admin Guide (EN)

- Server: `agentguard-server` (axum, embedded assets). Configure via env: `AGENTGUARD_DB`, `AGENTGUARD_COST_BUDGET`, `AGENTGUARD_TX`.
- Updater: `agentguard-updater` (port 8790). Private Ed25519 key lives only in `keys/updater.key` on the update server.
- Staging deployment: `deploy/systemd/agentguard-updater.service`, `deploy/Dockerfile`, `deploy/Caddyfile.snippet` (hardened: ProtectSystem=strict, MemoryMax, dedicated user).
- Update security: signed manifests, SHA-256 artifact hashes, downgrade protection, rollback pointer. Never install unsigned updates.
- Optimization transactions: snapshot -> measure before -> change -> measure after -> automatic rollback on regression (>20% drop).
