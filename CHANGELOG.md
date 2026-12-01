# Changelog

## 1.0.1
- Per-tier release packages (starter/basic/advanced/pro/complete) with pre-issued offline license keys
- Vendor public key embedded in CLI; license auto-discovery (env, ./license.json, ~/.agentguard/license.json)
- Upgrade mechanism: new signed key via `license-issue --tier <higher>`

## 1.0.0 (release candidate)
- Hardware inventory, provider discovery (Strata, llama.cpp, Ollama, Hermes, OpenClaw)
- VRAM/KV calculator, benchmark engine with SQLite history
- Cloud price comparison with secret masking and cost budget
- 5-stage optimization pipeline with snapshot/rollback transactions
- Rule engine (memory, temperature, health, cost)
- Signed update service (Ed25519 manifests, SHA-256, downgrade protection) — E2E tested
- Offline licensing with feature gating (5 tiers)
- Web UI v4 (13 pages, dark mode)

## 0.1.0-alpha
- Workspace scaffold, read-only hardware scan, provider adapters, UI v1, /kanban view
