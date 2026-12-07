# Changelog

## Unreleased (feature branch, post-1.0.2)
- Model & engine catalog (`catalog.rs`): 25 models × quant variants, 5 engines, VRAM-budget fit + score ranking — all values marked `basis="theoretical"` until benchmark-verified
- Cost model (`cost.rs`): local inference vs. cloud in EUR (electricity + amortization), env overrides (`AGENTGUARD_EUR_KWH`, `AGENTGUARD_HW_W`, `AGENTGUARD_HOURS`, `AGENTGUARD_HW_PRICE`, `AGENTGUARD_AMORT_MONTHS`)
- Direction-aware drift detection (`rules::check_drift`): latency metrics (ttft_ms, *_latency) improve when falling, throughput (decode_tps) when rising; 1× threshold = warning, 2× = critical
- CLI: `wizard` (S1: "what fits on my PC?"), `compare` (S2: current vs. catalog alternatives), `cost`, `doctor` — each behind its license feature gate
- Server: `/api/catalog`, `/api/compare`, `/api/cost`, `/api/doctor` (stable JSON surface for agents/MCP)
- Every optimizer recommendation now carries `evidence[]` (proofs, not claims)
- CLI `optimize`: dry-run optimization proposals (what/why/proof/how-to-measure/how-to-rollback) — never auto-applies; system services are never restarted automatically
- Fix: `license-issue` no longer pollutes stdout (verification info moved to stderr) — issued license files are directly usable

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
