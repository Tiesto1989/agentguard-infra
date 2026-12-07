# AgentGuard Security Model (EN)

1. **Read-only host scans**: only /proc, /sys, nvidia-smi (read). No product configuration is ever modified.
2. **Secrets**: all reports are scrubbed (sk-, AIza, Bearer, JWT patterns). Keys never appear in logs, reports or git.
3. **Updates**: Ed25519-signed manifests + SHA-256 artifact hashes; tampered manifests and corrupted artifacts are rejected (verified by E2E test).
4. **Optimization changes**: only inside isolated test configs or after explicit manual approval; mandatory snapshot + rollback.
5. **No telemetry**: offline licensing, no license server required, no phone-home.
