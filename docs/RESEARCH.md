# AgentGuard — Markt-, Wettbewerbs- & Namenskonflikt-Recherche (M1-01)

Stand: 2026-12-01. Quellen sind live abgefragt (Web-Suche); Domains nur teilweise prüfbar (RDAP/whois aus diesem Netzwerk blockiert — als UNKNOWN markiert, nicht als frei behauptet).

## 1. Produktpositionierung

AgentGuard = **local-first Analyse-, Benchmark- und Optimierungsplattform für KI-Infrastrukturen** (lokale Inferenz-Engines wie Strata, llama.cpp, Ollama; Agenten-Frameworks wie Hermes, OpenClaw; Cloud-APIs). Kernwerte: Hardware-Inventar, reproduzierbare Benchmarks, VRAM-Kalkulation, signierte Updates, Offline-Lizenz.

## 2. Namenskonflikte (IST-Bestand)

Der Name "AgentGuard" ist im **Agent-Sicherheits**-Segment bereits stark besetzt:

| Projekt | Art | Positionierung | Quelle |
|---|---|---|---|
| WhitzardAgent/AgentGuard | OSS (GitHub) | Zero-Trust-Security-Foundation für AI-Agenten (Tool-Call-Filtering, Auditing) | https://github.com/WhitzardAgent/AgentGuard |
| GoPlusSecurity/agentguard | OSS | Security-Hooks/Skill-Scan für OpenClaw-Agenten | https://github.com/GoPlusSecurity/agentguard |
| Prakhar998/agentguard | OSS (0 Stars) | LLM-Agent-Failure-Prediction (Python) | https://github.com/Prakhar998/agentguard |
| MukundaKatta/agentguard-rs | Crate `agentguard` auf crates.io (v0.1.0, MIT, 26 Downloads) | Network-Egress-Allowlist für Agent-Tools | https://crates.io/crates/agentguard |
| MyPatric69/agentguard | OSS | Governance-Layer (Pre-flight-Checks) | https://github.com/MyPatric69/agentguard |
| agentguard.space | Produkt | "Firewall for MCP/A2A agents", MIT, local-first, eine Binary | https://agentguard.space/ |
| useagentguard.com | Produkt (SaaS) | Security- & Cost-Control-Layer, Free-Tier 10K Calls | https://useagentguard.com/ |
| agentguard.run | Produkt | Tool-Call-Checkpoints/Limits für Agenten | https://agentguard.run/ |
| Gumroad: "AgentGuard — AI Agent Firewall Pro" ($100) | kommerziell | WordPress-Agent-Sandbox | https://sadiqali50.gumroad.com/l/pro |
| Gumroad: "AgentGuard OS" n8n ($19) | kommerziell | PII-Redaktor/Prompt-Injection-Firewall | https://mohimbegim.gumroad.com/l/agentguard-n8n |

**crates.io-Konflikt konkret:** Der Crate-Name `agentguard` ist vergeben (v0.1.0, MIT). Unsere Crate-Namen sind Workspace-interne Pakete (`agentguard-core`, `agentguard-cli`, `agentguard-server`, `agentguard-providers`) — keine Veröffentlichung auf crates.io nötig; falls später veröffentlicht, sind die zusammengesetzten Namen frei.

## 3. Wettbewerbsanalyse (Funktions-Kern)

Kein gefundener Wettbewerber abdeckt den **Infrastruktur-Kern** (Hardware-Scan + Inferenz-Benchmarks + VRAM-Kalkulator + Optimierungs-/Rollback-Engine für lokale Inferenz-Stacks):

- **llama.cpp/Ollama-UIs** (z.B. OpenWebUI, LlamaUI): Chat-UIs, keine Hardware-Analyse/Benchmarks mit Historie.
- **LLM-Observability (Langfuse, Helicone, useagentguard.com)**: Cloud-lastig, Call-Tracking, keine lokale GPU/VRAM-Optimierung.
- **Agent-Security-Tools (die o.g. AgentGuard-Projekte)**: Sicherheit, nicht Performance/Infrastruktur.
- **Benchmark-Tools (llm-bench, llama.cpp bench)**: Einzeltools ohne Provider-Abstraktion, UI, Lizenz- oder Update-Service.

**Marktlücke (ASSUMPTION, gestützt durch die Suche):** Local-first "Infrastruktur-Cockpit" für heterogene KI-Stacks (Strata/llama.cpp/Ollama/Cloud) mit Messwerten statt Schätzungen und signierten Updates.

## 4. Domain-Status

- `agentguard.space`, `agentguard.run`, `useagentguard.com` — belegt (live beobachtet).
- `agentguard.app`, `agentguard.dev`, `agentguard.io`, `agentguard.de`, `agentguard.tools`, `agentguard.systems` — **UNKNOWN** (RDAP/whois aus diesem Netzwerk nicht erreichbar; vor Kauf manuell prüfen).

## 5. Risikobewertung & Empfehlung

- **Namensrisiko: mittel.** Die existierenden "AgentGuard"-Projekte sind überwiegend MIT-lizenziert, klein und thematisch (Security-Firewall) klar unterscheidbar von unserer Positionierung (Infrastruktur-Analyse/Optimierung). Eine eingetragene Marke konnte nicht geprüft werden (UNKNOWN).
- **Empfehlung:** Produktname **AgentGuard** mit unterscheidendem Zusatz in allen öffentlichen Assets: **"AgentGuard Infra"** (oder "AgentGuard Local") — Domain-Check vor Launch, ggf. `agentguard.sh`/`agentguard.tools`. Gumroad-Slug eindeutig: `agentguard-infra`.
- **Differenzierer, die wir hart bewerben:** echte Benchmarks (keine Raten), Provider-agnostische Adapter (Strata ≠ llama.cpp), signierte Offline-Lizenzen, Read-Only-Scans, Rollback-Garantie.

## 6. Fazit

Name ist in der Security-Nische besetzt, in der **Infrastruktur-/Benchmark-Nische nicht**. Produktdifferenzierung ist stark genug für einen Launch unter "AgentGuard (Infra)". Kein Blocker.
