# AgentGuard — Architektur (M1-02)

## 1. Crate-Layout (Cargo-Workspace)

```
agentguard/
├── Cargo.toml                      # workspace
├── crates/
│   ├── agentguard-core/            # Hardware-Scan, Kalkulator, Benchmark, Regeln, Lizenz, Reports
│   ├── agentguard-providers/       # Provider-Adapter (strata, llama.cpp, ollama, hermes, openclaw, cloud-*)
│   ├── agentguard-cli/             # clap-CLI: scan, bench, optimize, update, report, license
│   ├── agentguard-server/          # axum-Web-UI (embedded assets) + /kanban + API
│   └── agentguard-updater/         # signierter Update-Server + Manifest-Verifikation (M4)
├── kanban/board.json               # Single Source of Truth
├── STATE.md                        # Kompakt-Resume (max 40 Zeilen)
├── docs/                           # RESEARCH.md, ARCHITECTURE.md, de/, en/
└── scripts/                        # sync_kanban.py, browser_check.mjs, build_release.sh, cleanroom_test.sh
```

Abhängigkeiten: core (serde, sqlx/sqlite ab M2), providers (tokio, serde), server (axum, tokio, serde_json), cli (clap, serde_json), updater (ed25519-dalek, sha2, rustls).

## 2. Provider-Adapter-Trait (Kern der Engine-Unabhängigkeit)

```rust
pub trait ProviderAdapter {
    fn name(&self) -> &str;
    fn detect(&self) -> Result<ProviderStatus, DetectError>;
    fn inspect(&self) -> Result<ProviderInfo, NotSupported>;
    fn capabilities(&self) -> Capabilities;
    fn benchmark(&self, spec: &BenchmarkSpec) -> Result<BenchmarkResult, NotSupported>;
    fn recommend(&self, hw: &HardwareInventory) -> Result<Vec<Recommendation>, NotSupported>;
    fn optimize(&self, plan: &OptimizationPlan) -> Result<OptimizationOutcome, NotSupported>;
    fn rollback(&self, snapshot: &Snapshot) -> Result<(), NotSupported>;
    fn health_check(&self) -> Result<HealthStatus, NotSupported>;
}
```

- Nicht unterstützte Methoden liefern explizit `Err(NotSupported { method, provider })` — niemals stillschweigende Defaults oder erfundene Werte.
- `Strata` ist ein **eigener Adapter** mit eigener Discovery (Port 8280, Reasoning-/Vision-Flags, Swift-IQ Quantisierung), niemals gleichgesetzt mit llama.cpp.
- Discovery ist testbar: `ProcessProbe`/`PortProbe` sind injizierbare Traits; Tests arbeiten mit Fakes, Live-Scans mit echten Proben.

## 3. Discovery-Strategie pro Provider

| Provider | Signale | Health/Version |
|---|---|---|
| strata | Binary `strata`, systemd-Unit, Port 8280 | GET /health, /v1/models |
| llama.cpp | Binary `llama-server`, Ports 8080/8000 | GET /health, /version |
| ollama | Binary `ollama`, Port 11434 | GET /api/version |
| hermes | Binary `hermes`, Config `~/.hermes` | CLI `hermes --version` |
| openclaw | Binary `openclaw`, Config `~/.openclaw` | CLI `openclaw --version` |

HTTP-Probe: minimaler HTTP/1.1-GET über `TcpStream` (keine reqwest-Abhängigkeit, volle Kontrolle, read-only).

## 4. Datenfluss

```
Hardware-Scan (read-only sysfs/proc/nvidia-smi)
   → HardwareInventory (JSON)
Provider-Discovery → ProviderStatus[]
   → Benchmark-Engine (TTFT, Prefill, Decode, Peak-RAM/VRAM)
   → SQLite-Historie (agentguard.db)
   → Kalkulator (theoretisch) vs. Benchmark (gemessen) — getrennte Felder, nie vermischt
   → Optimierungs-Pipeline (Analyze→Recommend→Approval→Controlled Auto→Monitor)
   → Backup/Rollback-Transaktionen (Snapshot vor jeder Änderung)
   → Reports (JSON/HTML/Markdown) — Secrets maskiert
```

## 5. Sicherheit

- Scans strikt read-only; Optimierungen nur in isolierter Test-Config oder nach expliziter Freigabe.
- Secrets: API-Keys werden nie geloggt/berichtet (Masking-Tests als Gate).
- Updates: Ed25519-signierte Manifeste + SHA-256-Hashes (TUF-artig), Downgrade-Schutz, keine Remote-Shell.
- Lizenzen: offline validierbare Ed25519-Signaturen, keine Telemetrie.
- Kein Command-Injection: keine unvalidierten Shell-Strings; Prozessaufrufe nur mit festen Argumentlisten.

## 6. Web-UI

Axum liefert embedded HTML/CSS/JS (include_str!), Dark-Mode-First, keine Framework-Ballast.
Seiten: `/` Overview, `/infra`, `/providers`, `/models`, `/benchmarks`, `/optimize`, `/monitoring`, `/backup`, `/security`, `/updates`, `/settings`, `/license`, `/kanban` (read-only board.json).
API: `/api/hardware`, `/api/providers`, `/api/benchmarks`, `/api/kanban`, `/api/export.{json,html,md}`.
Host/Port konfigurierbar: `AGENTGUARD_HOST` (Default 0.0.0.0), `AGENTGUARD_PORT` (Default 8787).
