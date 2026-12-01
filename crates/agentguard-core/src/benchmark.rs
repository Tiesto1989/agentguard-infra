//! Benchmark-Engine: TTFT, Prefill tok/s, Decode tok/s, Peak RAM/VRAM.
//! Alle Werte sind gemessen (kind = "measured"), mit reproduzierbaren Metadaten.

use crate::http::http_post_stream;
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

pub fn run_benchmark(target: &BenchmarkTarget, prompt_tokens: usize, max_output_tokens: usize, timeout_ms: u64) -> Result<BenchmarkRun, String> {
    let prompt = "word ".repeat(prompt_tokens.max(1));
    let body = serde_json::json!({
        "model": target.model,
        "messages": [{"role": "user", "content": prompt}],
        "max_tokens": max_output_tokens,
        "stream": true,
    });
    let body_str = body.to_string();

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
}
