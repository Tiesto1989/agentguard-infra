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
}
