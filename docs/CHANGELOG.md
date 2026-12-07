# Changelog

## 1.0.2
- M7 Closed-Loop-Tuning-Engine: Engine-Parameter-Registry (llama.cpp/Strata/Ollama, Werte aus echten --help), Multi-Pass-Hill-Climbing-Sweep, Sweep-Modi Fast/Standard/Full (`--full`), `--engine`-Flag
- Apply/Rollback-Loop für Strata und llama.cpp inkl. Auto-Stop/Restore des erkannten Dienstes vor dem Sweep; robuster Spawn (kein Panic bei ungültigen Kandidaten)
- /tuning Web-UI: Sweep-Modi, Engine-Auswahl, Apply/Rollback direkt im Browser
- Benchmark-Enhancements: GPU-Contention-Erkennung (gpu_util_max_pct, Flag bei contention>=50%), Agent-Trigger-Defense mit Process-Tree-Pause, neuer `baseline`-Command (isolierter Referenz-llama-server, Auto-Restore)
- Ollama- und Strata-Tuning-Engines (tune_ollama, tune_strata), Chunked-HTTP-Decoding-Fix
- License-Import + Feature-Gating ueber CLI und API
- Kanban-Board-Pfadsuche: absoluter Pfad bevorzugt, robustere Fallback-Kette
- Web-UI-Screenshots aktualisiert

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
