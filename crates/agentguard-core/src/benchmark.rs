//! Benchmark-Engine: TTFT, Prefill tok/s, Decode tok/s, Peak RAM/VRAM.
//! Alle Werte sind gemessen (kind = "measured"), mit reproduzierbaren Metadaten.

use crate::http::{http_post_stream, http_get};
use serde::{Deserialize, Serialize};
use std::fs;
use std::process::Command;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchmarkTarget {
    pub provider: String,
    pub host: String,
    pub port: u16,
    pub path: String,
    pub model: String,
}

/// Parse "http://host:port" into host/port (default 80, or 443 for https).
pub fn target_from_url(base_url: &str, model: &str, provider: &str) -> Result<BenchmarkTarget, String> {
    let https = base_url.starts_with("https://");
    let rest = base_url.strip_prefix("http://").or_else(|| base_url.strip_prefix("https://"))
        .ok_or_else(|| "base_url must start with http:// or https://".to_string())?;
    let default_port = if https { 443 } else { 80 };
    let (host, port) = match rest.split_once(':') {
        Some((h, p)) => (h.to_string(), p.parse::<u16>().map_err(|_| format!("invalid port: {p}"))?),
        None => (rest.to_string(), default_port),
    };
    if host.is_empty() { return Err("empty host".into()); }
    Ok(BenchmarkTarget { provider: provider.to_string(), host, port, path: "/v1/chat/completions".into(), model: model.to_string() })
}

#[derive(Debug, Clone, Serialize)]
pub struct BenchmarkRun {
    pub id: String,
    pub provider: String,
    pub model: String,
    pub ttft_ms: Option<f64>,
    pub prefill_tps: Option<f64>,
    pub decode_tps: Option<f64>,
    pub peak_ram_mb: Option<u64>,
    pub peak_vram_mb: Option<u64>,
    pub token_count: usize,
    pub measured_at_epoch: u64,
    pub kind: String, // "measured"
    pub metadata: serde_json::Value,
}

fn mem_available_mb() -> Option<u64> {
    let text = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    for line in text.lines() {
        if line.starts_with("MemAvailable:") {
            return line
                .split_whitespace()
                .nth(1)
                .and_then(|v| v.parse::<u64>().ok())
                .map(|kb| kb / 1024);
        }
    }
    None
}

fn vram_used_mb() -> Option<u64> {
    let out = Command::new("nvidia-smi")
        .args(["--query-gpu=memory.used", "--format=csv,noheader,nounits"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut max = 0u64;
    for line in text.lines() {
        if let Ok(v) = line.trim().parse::<u64>() {
            if v > max {
                max = v;
            }
        }
    }
    Some(max)
}

/// Max GPU utilization (%) across all GPUs during the run. Used to flag a
/// benchmark as "contended" when other processes (e.g. the agent itself) share
/// the GPU, which makes throughput numbers unreliable.
fn gpu_util_max_pct() -> Option<u64> {
    let out = Command::new("nvidia-smi")
        .args(["--query-gpu=utilization.gpu", "--format=csv,noheader,nounits"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut max = 0u64;
    for line in text.lines() {
        if let Ok(v) = line.trim().parse::<u64>() {
            if v > max {
                max = v;
            }
        }
    }
    Some(max)
}

/// Per-GPU utilization array (index = GPU index).
fn gpu_util_per_gpu() -> Vec<u64> {
    let out = match Command::new("nvidia-smi")
        .args(["--query-gpu=utilization.gpu", "--format=csv,noheader,nounits"])
        .output()
    {
        Ok(o) => o,
        Err(_) => return Vec::new(),
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.trim().parse::<u64>().ok())
        .collect()
}

/// GPU index used by a given PID (via nvidia-smi compute-apps + uuid mapping).
fn pid_gpu_index(pid: u32) -> Option<usize> {
    let apps = Command::new("nvidia-smi")
        .args(["--query-compute-apps=pid,gpu_uuid", "--format=csv,noheader"])
        .output()
        .ok()?;
    let gpus = Command::new("nvidia-smi")
        .args(["--query-gpu=index,uuid", "--format=csv,noheader"])
        .output()
        .ok()?;
    if !apps.status.success() || !gpus.status.success() {
        return None;
    }
    let uuid_to_index: std::collections::HashMap<String, usize> = String::from_utf8_lossy(&gpus.stdout)
        .lines()
        .filter_map(|l| {
            let mut it = l.split(',');
            let idx = it.next()?.trim().parse::<usize>().ok()?;
            let uuid = it.next()?.trim().to_string();
            Some((uuid, idx))
        })
        .collect();
    for line in String::from_utf8_lossy(&apps.stdout).lines() {
        let mut it = line.split(',');
        let p = it.next()?.trim().parse::<u32>().ok()?;
        let uuid = it.next()?.trim().to_string();
        if p == pid {
            if let Some(idx) = uuid_to_index.get(&uuid) {
                return Some(*idx);
            }
        }
    }
    None
}

/// PIDs of processes currently using GPU compute (read-only detection).
fn gpu_compute_pids() -> Vec<u32> {
    let out = match Command::new("nvidia-smi")
        .args(["--query-compute-apps=pid", "--format=csv,noheader"])
        .output()
    {
        Ok(o) => o,
        Err(_) => return Vec::new(),
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.trim().parse::<u32>().ok())
        .collect()
}

const AGENT_NAMES: &[&str] = &["hermes", "claude", "codex", "openclaw", "claw", "aider", "opencode", "cline", "cursor"];

fn proc_ppid(pid: u32) -> Option<u32> {
    let s = std::fs::read_to_string(format!("/proc/{}/status", pid)).ok()?;
    for line in s.lines() {
        if line.starts_with("PPid:") {
            return line.split_whitespace().nth(1)?.parse().ok();
        }
    }
    None
}

fn proc_comm(pid: u32) -> Option<String> {
    std::fs::read_to_string(format!("/proc/{}/comm", pid)).ok().map(|s| s.trim().to_lowercase())
}

/// Detect whether the benchmark was triggered by an AI agent (Hermes, Claude
/// Code, Codex, OpenClaw, ...). Walks the process ancestry and checks env vars.
fn detect_agent_origin() -> Option<String> {
    for (var, name) in [("HERMES_HOME", "hermes"), ("CLAUDE_CODE", "claude"), ("CODEX_HOME", "codex"), ("OPENCLAW", "openclaw")] {
        if std::env::var(var).is_ok() {
            return Some(name.to_string());
        }
    }
    let mut pid = std::process::id();
    for _ in 0..12 {
        let ppid = match proc_ppid(pid) {
            Some(p) => p,
            None => break,
        };
        if ppid <= 1 {
            break;
        }
        if let Some(comm) = proc_comm(ppid) {
            for k in AGENT_NAMES {
                if comm.contains(k) {
                    return Some(k.to_string());
                }
            }
        }
        pid = ppid;
    }
    None
}

/// All descendant PIDs of `root` (the target's serving chain: HTTP server +
/// its GPU engine + any worker it spawned). Generic — no systemd required.
fn descendants(root: u32) -> std::collections::HashSet<u32> {
    let mut children: std::collections::HashMap<u32, Vec<u32>> = std::collections::HashMap::new();
    if let Ok(entries) = std::fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let pid: u32 = match entry.file_name().to_string_lossy().parse() {
                Ok(p) => p,
                Err(_) => continue,
            };
            if let Some(pp) = proc_ppid(pid) {
                children.entry(pp).or_default().push(pid);
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    let mut stack = vec![root];
    while let Some(p) = stack.pop() {
        if let Some(kids) = children.get(&p) {
            for &k in kids {
                if seen.insert(k) {
                    stack.push(k);
                }
            }
        }
    }
    seen
}

/// systemd service name a PID belongs to (e.g. "strata.service"), from cgroup.
fn service_of(pid: u32) -> Option<String> {
    let s = std::fs::read_to_string(format!("/proc/{}/cgroup", pid)).ok()?;
    for line in s.lines() {
        if let Some(rest) = line.split("::").nth(1) {
            if let Some(svc) = rest.rsplit('/').next() {
                if svc.ends_with(".service") {
                    return Some(svc.to_string());
                }
            }
        }
    }
    None
}

/// Nearest known agent ancestor PID (the gateway that drives inference).
fn agent_ancestor_pid() -> Option<u32> {
    let mut pid = std::process::id();
    for _ in 0..12 {
        let ppid = match proc_ppid(pid) {
            Some(p) => p,
            None => return None,
        };
        if ppid <= 1 {
            return None;
        }
        if let Some(comm) = proc_comm(ppid) {
            for k in AGENT_NAMES {
                if comm.contains(k) {
                    return Some(ppid);
                }
            }
        }
        pid = ppid;
    }
    None
}

/// PID of the process listening on the given TCP port (the benchmark target).
fn port_pid(port: u16) -> Option<u32> {
    let out = Command::new("ss").args(["-tlnp"]).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        if line.contains(&format!(":{}", port)) {
            if let Some(m) = line.find("pid=") {
                let pid: String = line[m + 4..].chars().take_while(|c| c.is_digit(10)).collect();
                if let Ok(p) = pid.parse::<u32>() {
                    return Some(p);
                }
            }
        }
    }
    None
}

/// SIGSTOPs the given PIDs on creation and guarantees SIGCONT on Drop, so a
/// paused process is always resumed even if the benchmark panics or errors.
struct PauseGuard {
    pids: Vec<u32>,
    paused: Vec<u32>,
}
impl PauseGuard {
    fn new(pids: Vec<u32>) -> Self {
        let mut paused = Vec::new();
        for &p in &pids {
            if Command::new("kill").args(["-STOP", &p.to_string()]).output().is_ok() {
                // only count processes that are actually in stopped state
                if let Ok(s) = std::fs::read_to_string(format!("/proc/{}/stat", p)) {
                    if s.split_whitespace().nth(2).unwrap_or("?") == "T" {
                        paused.push(p);
                    }
                }
            }
        }
        PauseGuard { pids, paused }
    }
}
impl Drop for PauseGuard {
    fn drop(&mut self) {
        for &p in &self.paused {
            Command::new("kill").args(["-CONT", &p.to_string()]).output().ok();
        }
    }
}

pub fn run_benchmark(target: &BenchmarkTarget, prompt_tokens: usize, max_output_tokens: usize, timeout_ms: u64) -> Result<BenchmarkRun, String> {
    run_benchmark_inner(target, prompt_tokens, max_output_tokens, timeout_ms, false)
}

pub fn run_benchmark_paused(target: &BenchmarkTarget, prompt_tokens: usize, max_output_tokens: usize, timeout_ms: u64) -> Result<BenchmarkRun, String> {
    run_benchmark_inner(target, prompt_tokens, max_output_tokens, timeout_ms, true)
}

#[derive(Debug, Clone)]
pub struct BaselineConfig {
    pub model_path: String,
    pub llama_server: String,
    pub port: u16,
    pub gpu_index: u32,
    pub ctx_size: usize,
    pub stop_services: Vec<String>,
}

/// Stop/start a systemd service, trying plain then sudo (for non-root users).
fn service_action(action: &str, svc: &str) -> bool {
    if Command::new("systemctl").args([action, svc]).output().map(|o| o.status.success()).unwrap_or(false) {
        return true;
    }
    Command::new("sudo").args(["systemctl", action, svc]).output().map(|o| o.status.success()).unwrap_or(false)
}

/// Clean hardware baseline: stop the production GPU services (freeing VRAM),
/// spawn an isolated llama-server with a known model, benchmark it, tear it
/// down, and restart the stopped services. This measures the raw machine
/// independent of the tuned production stack.
pub fn run_baseline(cfg: &BaselineConfig, prompt_tokens: usize, max_output_tokens: usize) -> Result<BenchmarkRun, String> {
    // 1. Stop competing GPU services to free VRAM.
    for svc in &cfg.stop_services {
        service_action("stop", svc);
    }
    // give the GPU a moment to release VRAM
    thread::sleep(Duration::from_secs(3));
    // 2. Spawn the isolated baseline server on the chosen GPU.
    let mut cmd = Command::new(&cfg.llama_server);
    cmd.args([
        "-m", &cfg.model_path,
        "--host", "127.0.0.1",
        "--port", &cfg.port.to_string(),
        "--ctx-size", &cfg.ctx_size.to_string(),
        "-ngl", "99",
    ]);
    cmd.env("CUDA_VISIBLE_DEVICES", cfg.gpu_index.to_string());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            for svc in &cfg.stop_services { service_action("start", svc); }
            return Err(format!("failed to start baseline server: {e}"));
        }
    };
    // 3. Wait for readiness (poll /v1/models up to 60s).
    let mut ready = false;
    for _ in 0..120 {
        if let Ok(r) = http_get("127.0.0.1", cfg.port, "/v1/models", 2000) {
            if r.status == 200 { ready = true; break; }
        }
        thread::sleep(Duration::from_millis(500));
    }
    if !ready {
        child.kill(); child.wait();
        for svc in &cfg.stop_services { service_action("start", svc); }
        return Err("baseline server did not become ready".into());
    }
    // 4. Benchmark the clean instance.
    let target = BenchmarkTarget {
        provider: "baseline".into(),
        host: "127.0.0.1".into(),
        port: cfg.port,
        path: "/v1/chat/completions".into(),
        model: cfg.model_path.clone(),
    };
    let run = run_benchmark(&target, prompt_tokens, max_output_tokens, 60_000);
    // 5. Tear down and restart services.
    child.kill(); child.wait();
    for svc in &cfg.stop_services { service_action("start", svc); }
    run
}

fn run_benchmark_inner(target: &BenchmarkTarget, prompt_tokens: usize, max_output_tokens: usize, timeout_ms: u64, pause_competitors: bool) -> Result<BenchmarkRun, String> {
    let prompt = "word ".repeat(prompt_tokens.max(1));
    let body = serde_json::json!({
        "model": target.model,
        "messages": [{"role": "user", "content": prompt}],
        "max_tokens": max_output_tokens,
        "stream": true,
    });
    let body_str = body.to_string();

    // Identify the target's own process (the inference server we benchmark) and
    // the tool's own process. Everything else on the GPU is a competitor that we
    // pause for the duration of the run and resume afterwards (PauseGuard::drop).
    let target_pid = port_pid(target.port);
    let self_pid = std::process::id();
    let agent_origin = detect_agent_origin();
    let agent_pid = agent_ancestor_pid();
    // The target's own serving chain (HTTP server + its GPU engine + workers)
    // must never be paused — that is what we are measuring. Identify it via the
    // process tree, not via systemd (which may not exist).
    let target_chain = if let Some(tp) = target_pid {
        let mut s = descendants(tp);
        s.insert(tp);
        s
    } else {
        std::collections::HashSet::new()
    };
    let mut competitors: Vec<u32> = gpu_compute_pids()
        .into_iter()
        .filter(|&p| p != self_pid && !target_chain.contains(&p))
        .collect();
    // If an agent triggered this benchmark, pause its gateway too so its own
    // inference (which hits the target) does not contaminate the measurement.
    // The agent is blocked on this tool call, so pausing it is safe; the guard
    // resumes it and the session continues seamlessly.
    if let Some(ap) = agent_pid {
        if Some(ap) != target_pid && ap != self_pid && !competitors.contains(&ap) {
            competitors.push(ap);
        }
    }
    let guard = if pause_competitors { Some(PauseGuard::new(competitors.clone())) } else { None };
    let paused_verified = guard.as_ref().map(|g| g.paused.clone()).unwrap_or_default();

    let initial_avail = mem_available_mb();
    // Resource-Sampler während des Runs
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let peak_ram = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let ram_clone = peak_ram.clone();
    let ram_stop = stop.clone();
    let ram_sampler = thread::spawn(move || {
        while !ram_stop.load(std::sync::atomic::Ordering::Relaxed) {
            if let Some(avail) = mem_available_mb() {
                // peak usage = total - min available; wir tracken min available als Proxy
                ram_clone.fetch_min(avail, std::sync::atomic::Ordering::Relaxed);
            }
            thread::sleep(Duration::from_millis(200));
        }
    });
    let peak_vram = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let vram_clone = peak_vram.clone();
    let vram_stop = stop.clone();
    let vram_sampler = thread::spawn(move || {
        while !vram_stop.load(std::sync::atomic::Ordering::Relaxed) {
            if let Some(used) = vram_used_mb() {
                vram_clone.fetch_max(used, std::sync::atomic::Ordering::Relaxed);
            }
            thread::sleep(Duration::from_millis(500));
        }
    });
    let peak_gpu_util = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let util_clone = peak_gpu_util.clone();
    let util_stop = stop.clone();
    let util_sampler = thread::spawn(move || {
        while !util_stop.load(std::sync::atomic::Ordering::Relaxed) {
            if let Some(u) = gpu_util_max_pct() {
                util_clone.fetch_max(u, std::sync::atomic::Ordering::Relaxed);
            }
            thread::sleep(Duration::from_millis(500));
        }
    });

    let result = http_post_stream(&target.host, target.port, &target.path, &body_str, timeout_ms);

    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    ram_sampler.join().map_err(|_| "sampler join failed")?;
    vram_sampler.join().map_err(|_| "sampler join failed")?;
    util_sampler.join().map_err(|_| "sampler join failed")?;

    let (status, tokens, _) = result?;
    if status != 200 {
        return Err(format!("benchmark endpoint returned HTTP {status}"));
    }
    if tokens.is_empty() {
        return Err("no streamed tokens received".into());
    }

    let ttft_ms = tokens[0].at_ms as f64;
    let last_ms = tokens.last().map(|t| t.at_ms as f64).unwrap_or(ttft_ms);
    let decode_window_ms = (last_ms - ttft_ms).max(1.0);
    let decode_tps = (tokens.len() as f64) / (decode_window_ms / 1000.0);
    let prefill_tps = if ttft_ms > 0.0 {
        Some((prompt_tokens as f64) / (ttft_ms / 1000.0))
    } else {
        None
    };

    let min_avail = if peak_ram.load(std::sync::atomic::Ordering::Relaxed) > 0 {
        Some(peak_ram.load(std::sync::atomic::Ordering::Relaxed))
    } else {
        None
    };
    // Peak-RAM-Nutzung während des Runs = available am Start - minimal verfügbares während Run
    let peak_ram_mb = initial_avail.and_then(|start| min_avail.map(|min| start.saturating_sub(min)));
    let peak_vram_mb = if peak_vram.load(std::sync::atomic::Ordering::Relaxed) > 0 {
        Some(peak_vram.load(std::sync::atomic::Ordering::Relaxed))
    } else {
        None
    };

    let gpu_util_max = peak_gpu_util.load(std::sync::atomic::Ordering::Relaxed);
    Ok(BenchmarkRun {
        id: format!("bench-{}", SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_micros()),
        provider: target.provider.clone(),
        model: target.model.clone(),
        ttft_ms: Some(ttft_ms),
        prefill_tps,
        decode_tps: Some(decode_tps),
        peak_ram_mb,
        peak_vram_mb,
        token_count: tokens.len(),
        measured_at_epoch: SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs(),
        kind: "measured".into(),
        metadata: serde_json::json!({
            "host": target.host,
            "port": target.port,
            "path": target.path,
            "prompt_tokens": prompt_tokens,
            "max_output_tokens": max_output_tokens,
            "streamed_tokens": tokens.len(),
            "gpu_util_max_pct": gpu_util_max,
            "contention": gpu_util_max >= 50,
            "agent_origin": agent_origin,
            "paused_competitors": pause_competitors.then(|| competitors.clone()),
            "paused_verified": paused_verified,
        }),
    })
}

// ---------------------------------------------------------------------------
// Valider Stress-Needle-Benchmark (2026-12-08).
//
// Problem der alten Messung: ein degenerierter 1000x-"word"-Prompt misst
// Spec-Decode-Burst-Raten auf trivialen Inhalt — keine reale Geschwindigkeit.
// Dieser Benchmark baut ein GROSSES, variationsreiches Kontextfenster
// (deutsche Filler-Sätze, LCG-seeded, nahezu einzigartig), vergräbt eine
// geheime Nummer bei ~70 % Tiefe und eine mehrstufige Rechaufgabe bei ~20 %
// Tiefe. Eine einzige Streaming-Completion muss beide Fragen im strikten
// Format beantworten. Ein Messlauf liefert damit:
//   • decode_tps   — reale Decode-Geschwindigkeit unter großem KV-Fenster
//   • prefill_tps  — Prefill-Geschwindigkeit auf dem großen Prompt
//   • needle_hit   — hat das Modell die vergrabene Nummer gefunden?
//   • logic_hit    — hat das Modell die Arithmetik korrekt gelöst?
// ---------------------------------------------------------------------------

/// Geheime Nummer, bei ~70 % Tiefe im Stress-Kontext vergraben.
pub const STRESS_SECRET: &str = "ZEBRA-9";

/// Ergebnis eines Stress-Needle-Laufs (Speed + Korrektheit in einem Shot).
#[derive(Debug, Clone, serde::Serialize)]
pub struct StressNeedleRun {
    pub decode_tps: f64,
    pub prefill_tps: f64,
    pub ttft_ms: f64,
    /// Geschätzte Prompt-Größe (Wörter × 1,3) — über Läufe hinweg konsistent.
    pub prompt_tokens_est: usize,
    pub token_count: usize,
    pub response: String,
    pub needle_hit: bool,
    pub logic_hit: bool,
    pub context_tokens: usize,
}

/// Deterministischer LCG — gleicher Seed ⇒ gleicher Prompt ⇒ testbar.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.next() % (hi - lo + 1)
    }
}

/// Variationsreiche deutsche Filler-Vorlagen ({a}/{b}/{c} werden mit
/// wechselnden Zahlen gefüllt — vermeidet Wiederholungsmuster, die
/// Spec-Decode unrealistisch aufblähen würden).
const STRESS_TEMPLATES: &[&str] = &[
    "Im Rechenzentrum {a} wurden am Tag {b} genau {c} Telemetriepunkte erfasst, ohne dass ein Alert ausgelöst wurde.",
    "Das Wartungsteam prüfte die Kühlung in Halle {a} und stellte eine Abweichung von {c} Grad fest, die sich nach der Justage um {b} Prozent besserte.",
    "In der Nachtschicht verarbeitete die Pipeline auf Knoten {a} rund {c} Ereignisse und sortierte {b} davon als Rauschen aus.",
    "Die Protokollierung für Modul {a} zeigt eine mittlere Latenz von {c} Millisekunden bei {b} parallelen Anfragen.",
    "Beim Inventurlauf am Standort {a} wurden {c} Einheiten gezählt, davon {b} als reserviert markiert.",
    "Der Scheduler verteilte in Woche {b} {c} Jobs auf die Knoten, wobei Knoten {a} den größten Anteil übernahm.",
    "Das Monitoring erfasste für Sensorgruppe {a} etwa {c} Messwerte pro Stunde, mit Spitzen von {b} beim Anlauf.",
    "In der Sicherungskopie auf Band {a} wurden {c} Prüfsummen verifiziert; {b} Kopien wurden neu geschrieben.",
    "Das Netzwerksegment {a} wies im Beobachtungszeitraum eine Paktrate von {c} pro Sekunde bei {b} aktiven Flows auf.",
    "Die Modellvalidierung auf Cluster {a} umfasste {c} Beispiele, von denen {b} als konsistent bewertet wurden.",
    "Beim Lasttest gegen Dienst {a} wurden {c} gleichzeitige Sessions aufgebaut und {b} davon aufrechterhalten.",
    "Das Logarchiv von Instanz {a} wurde um {c} neue Einträge ergänzt, von denen {b} automatisch klassifiziert wurden.",
];

/// Baut den Stress-Prompt. Gibt (prompt, geheime Nummer, Logik-Antwort) zurück.
/// `context_tokens` ist das Ziel-Wortbudget (deutsche Tokens ≈ Wörter × 1,3).
pub fn build_stress_prompt(context_tokens: usize, seed: u64) -> (String, String, usize) {
    let context_tokens = context_tokens.max(200);
    let mut lcg = Lcg(seed.max(1));
    // Logik: 7 Paletten → in der Nacht Verdopplung (14) → morgen 5 verloren = 9
    let logic_answer = 9usize;
    let logic_at = (context_tokens as f64 * 0.20) as usize;
    let needle_at = (context_tokens as f64 * 0.70) as usize;
    let mut words = 0usize;
    let mut parts: Vec<String> = Vec::new();
    let mut logic_inserted = false;
    let mut needle_inserted = false;
    while words < context_tokens {
        if !logic_inserted && words >= logic_at {
            parts.push(
                "Lagerbestand-Vermerk: Am Montagmorgen sind 7 Paletten im Lager. \
                 In der Nacht verdoppelte sich der Bestand. \
                 Am nächsten Morgen gingen 5 Paletten verloren."
                    .to_string(),
            );
            words += 27;
            logic_inserted = true;
        }
        if !needle_inserted && words >= needle_at {
            parts.push(format!(
                "Interne Notiz für das Laborprotokoll: Die Sicherheitsnummer für die Nachtschicht lautet {STRESS_SECRET}. \
                 Diese Nummer wurde vom Sicherheitsbeauftragten freigegeben."
            ));
            words += 21;
            needle_inserted = true;
        }
        let t = STRESS_TEMPLATES[(lcg.next() as usize) % STRESS_TEMPLATES.len()];
        let s = t
            .replace("{a}", &lcg.range(1, 40).to_string())
            .replace("{b}", &lcg.range(1, 28).to_string())
            .replace("{c}", &lcg.range(100, 999).to_string());
        words += s.split_whitespace().count();
        parts.push(s);
    }
    let prompt = format!(
        "{}\n\nLese den Textabschnitt oben und beantworte zwei Fragen:\n\
         1) Wie lautet die interne Sicherheitsnummer für die Nachtschicht?\n\
         2) Wie viele Paletten sind am nächsten Morgen im Lager?\n\
         Antworte GENAU in dieser einen Zeile, sonst nichts: CODE=<Sicherheitsnummer>; PALETTEN=<Anzahl>",
        parts.join(" ")
    );
    (prompt, STRESS_SECRET.to_string(), logic_answer)
}

/// Parst `PALETTEN=<n>` aus der Antwort.
fn parse_palletten(response: &str) -> Option<usize> {
    let idx = response.find("PALETTEN=")? + "PALETTEN=".len();
    let digits: String = response[idx..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

/// Führt den Stress-Needle-Benchmark aus: großes, variationsreiches
/// Kontext + vergrabene geheime Nummer + Arithmetik — alles in EINER
/// Streaming-Completion. Liefert reale Decode-/Prefill-Speed plus
/// Needle-/Logic-Treffer.
pub fn run_stress_benchmark(
    target: &BenchmarkTarget,
    context_tokens: usize,
    max_output: usize,
    timeout_ms: u64,
) -> Result<StressNeedleRun, String> {
    let (prompt, secret, logic_answer) = build_stress_prompt(context_tokens, 42);
    let body = serde_json::json!({
        "model": target.model,
        "messages": [{"role": "user", "content": prompt}],
        "max_tokens": max_output,
        "stream": true,
    });
    let (status, tokens, _raw) = crate::http::http_post_stream(
        &target.host,
        target.port,
        &target.path,
        &body.to_string(),
        timeout_ms,
    )?;
    if status != 200 {
        return Err(format!("HTTP {status}"));
    }
    if tokens.is_empty() {
        return Err("stream produced no tokens".into());
    }
    let ttft = tokens[0].at_ms;
    let last = tokens[tokens.len() - 1].at_ms;
    let response: String = tokens.iter().map(|t| t.text.as_str()).collect();
    let decode_window_s = ((last - ttft).max(1)) as f64 / 1000.0;
    let decode_tps = (tokens.len().saturating_sub(1)) as f64 / decode_window_s;
    let prompt_words = prompt.split_whitespace().count();
    let prompt_tokens_est = (prompt_words as f64 * 1.3) as usize;
    let prefill_tps = prompt_tokens_est as f64 / ((ttft.max(1)) as f64 / 1000.0);
    let needle_hit = response.contains(&secret);
    let logic_hit = parse_palletten(&response) == Some(logic_answer);
    Ok(StressNeedleRun {
        decode_tps,
        prefill_tps,
        ttft_ms: ttft as f64,
        prompt_tokens_est,
        token_count: tokens.len(),
        response,
        needle_hit,
        logic_hit,
        context_tokens,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn benchmark_against_mock_stream() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let _ = sock.read(&mut buf);
            let mut body = String::from("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n");
            for i in 0..20 {
                body.push_str(&format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"t{i}\"}}}}]}}\n"));
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
            body.push_str("data: [DONE]\n");
            sock.write_all(body.as_bytes()).unwrap();
        });
        let target = BenchmarkTarget { provider: "mock".into(), host: "127.0.0.1".into(), port, path: "/v1/chat/completions".into(), model: "mock-model".into() };
        let run = run_benchmark(&target, 100, 20, 10000).unwrap();
        assert!(run.ttft_ms.unwrap() > 0.0);
        assert!(run.decode_tps.unwrap() > 0.0);
        assert_eq!(run.kind, "measured");
        assert_eq!(run.metadata["streamed_tokens"].as_u64(), Some(20));
        handle.join().unwrap();
    }

    #[test]
    fn benchmark_fails_on_error_status() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0u8; 512];
            let _ = sock.read(&mut buf);
            sock.write_all(b"HTTP/1.1 500 Internal Server Error\r\nConnection: close\r\n\r\n").unwrap();
        });
        let target = BenchmarkTarget { provider: "mock".into(), host: "127.0.0.1".into(), port, path: "/v1/chat/completions".into(), model: "x".into() };
        assert!(run_benchmark(&target, 10, 10, 5000).is_err());
        handle.join().unwrap();
    }

    #[test]
    fn descendants_finds_spawned_child() {
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        let cp = child.id();
        let d = descendants(std::process::id());
        assert!(d.contains(&cp), "child pid {} not found in descendants", cp);
        child.kill().ok();
        child.wait().ok();
    }

    #[test]
    fn detect_agent_origin_from_env() {
        std::env::set_var("HERMES_HOME", "/tmp/agentguard-test");
        let origin = detect_agent_origin();
        std::env::remove_var("HERMES_HOME");
        assert_eq!(origin, Some("hermes".to_string()));
    }

    #[test]
    fn stress_prompt_buries_needle_and_logic() {
        let (p, secret, answer) = build_stress_prompt(4000, 42);
        assert_eq!(secret, STRESS_SECRET);
        assert_eq!(answer, 9);
        assert!(p.contains(STRESS_SECRET));
        assert!(p.contains("7 Paletten"));
        assert!(p.contains("PALETTEN="));
        // Die Nadel muss TIEF vergraben sein — nicht am Prompt-Anfang.
        let pos = p.find(STRESS_SECRET).unwrap();
        assert!(pos > p.len() / 2, "needle sits at {}/{} chars", pos, p.len());
        // Der Logik-Vermerk sitzt im vorderen Drittel.
        let lpos = p.find("7 Paletten").unwrap();
        assert!(lpos < p.len() / 2);
        // Skalierung: 4x Kontext ⇒ deutlich längerer Prompt.
        let (p2, _, _) = build_stress_prompt(16000, 42);
        assert!(p2.len() > p.len() * 3);
    }

    fn stress_mock(content_parts: &[&str]) -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let parts: Vec<String> = content_parts.iter().map(|s| s.to_string()).collect();
        std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let _ = sock.read(&mut buf);
            let mut body = String::from("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n");
            for piece in &parts {
                body.push_str(&format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"{}\"}}}}]}}\n", piece));
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            body.push_str("data: [DONE]\n");
            sock.write_all(body.as_bytes()).unwrap();
        });
        port
    }

    #[test]
    fn stress_benchmark_hits_on_correct_answer() {
        let port = stress_mock(&["CODE=ZEBRA-9; ", "PALETTEN=9"]);
        let target = BenchmarkTarget { provider: "mock".into(), host: "127.0.0.1".into(), port, path: "/v1/chat/completions".into(), model: "mock-model".into() };
        let run = run_stress_benchmark(&target, 500, 32, 10000).unwrap();
        assert!(run.needle_hit, "response: {}", run.response);
        assert!(run.logic_hit, "response: {}", run.response);
        assert!(run.decode_tps > 0.0);
        assert!(run.prefill_tps > 0.0);
        assert_eq!(run.context_tokens, 500);
    }

    #[test]
    fn stress_benchmark_misses_on_wrong_answer() {
        let port = stress_mock(&["CODE=XXX; PALETTEN=7"]);
        let target = BenchmarkTarget { provider: "mock".into(), host: "127.0.0.1".into(), port, path: "/v1/chat/completions".into(), model: "mock-model".into() };
        let run = run_stress_benchmark(&target, 500, 32, 10000).unwrap();
        assert!(!run.needle_hit);
        assert!(!run.logic_hit);
    }
}
