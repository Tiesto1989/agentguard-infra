# AgentGuard User Guide (EN)

## What it is
AgentGuard is a local-first, Rust-based platform to analyze, benchmark and safely optimize AI infrastructure: local inference engines (Strata, llama.cpp, Ollama, vLLM), agent frameworks (Hermes, OpenClaw) and cloud APIs (OpenAI, Anthropic, Gemini, OpenAI-compatible endpoints).

## CLI
- `agentguard scan` — read-only hardware inventory (CPU, RAM, GPUs via sysfs/nvidia-smi/PCIe)
- `agentguard providers` — provider discovery + health
- `agentguard bench --host 127.0.0.1 --port 8280 --model <model>` — measured TTFT, prefill/decode tok/s, peak RAM/VRAM (requires Advanced license)
- `agentguard report --format json|html|markdown` — export with secret scrubbing
- `agentguard update --url http://127.0.0.1:8790` — download, verify (Ed25519 + SHA-256) and install updates
- `agentguard license --key <file>` — validate offline license

## Web UI
Start `agentguard-server` (default 0.0.0.0:8787): Overview, Infrastructure, Providers, Models (VRAM calculator), Benchmarks, Optimize, Monitor, Backup, Security, License, Updates, Settings, Kanban.

## Principles
Every number is either **measured** or explicitly marked **theoretical**. No hidden telemetry.
