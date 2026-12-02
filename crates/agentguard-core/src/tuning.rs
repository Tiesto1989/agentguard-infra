//! Closed-Loop Tuning Engine.
//! Basis = bestehendes Setting (fix). Parameter schrittweise ergänzen/entfernen/fein-tunen,
//! jeweils nachmessen. Übernahme nur bei nachweislich besserer Messung + bestehender Logik-Tests.
//! Engines: Strata, llama.cpp, Ollama.

use crate::benchmark::{run_benchmark, BenchmarkTarget};
use std::collections::HashMap;
use std::process::Command;
use std::thread;
use std::time::Duration;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineInfo {
    pub engine: String,          // strata | llama | ollama
    pub service: String,         // systemd service name
    pub model: String,
    pub host: String,
    pub port: u16,
    pub params: HashMap<String, String>,
    pub config_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TuneStep {
    pub param: String,
    pub from: String,
    pub to: String,
    pub baseline_decode: f64,
    pub measured_decode: f64,
    pub improved: bool,
    pub needle_pass: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TuneResult {
    pub engine: String,
    pub baseline_decode: f64,
    pub baseline_ttft: f64,
    pub steps: Vec<TuneStep>,
    pub best_params: HashMap<String, String>,
    pub applied: bool,
}

/// Parse a llama.cpp-style cmdline into a param map (flag -> value).
fn parse_cmdline(cmdline: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    let tokens: Vec<String> = cmdline.split('\0').map(|s| s.to_string()).filter(|s| !s.is_empty()).collect();
    let mut i = 0;
    while i < tokens.len() {
        let t = &tokens[i];
        if t.starts_with('-') {
            // boolean flag or flag with following value
            if i + 1 < tokens.len() && !tokens[i + 1].starts_with('-') {
                m.insert(t.clone(), tokens[i + 1].clone());
                i += 2;
            } else {
                m.insert(t.clone(), "true".to_string());
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    m
}

/// Detect the running engine (strata > llama > ollama) read-only.
pub fn detect_engine() -> EngineInfo {
    // Strata
    let strata_active = Command::new("systemctl")
        .args(["is-active", "strata.service"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "active")
        .unwrap_or(false);
    if strata_active {
        let profile = "/home/fenris/.local/state/strata/launch/q2_0-128k.json";
        let mut params = HashMap::new();
        if let Ok(s) = std::fs::read_to_string(profile) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
                if let Some(args) = v["args"].as_array() {
                    let mut i = 0;
                    while i < args.len() {
                        let a = args[i].as_str().unwrap_or("");
                        if a.starts_with("--") {
                            if i + 1 < args.len() && !args[i + 1].as_str().unwrap_or("").starts_with("--") {
                                params.insert(a.to_string(), args[i + 1].as_str().unwrap_or("").to_string());
                                i += 2;
                            } else {
                                params.insert(a.to_string(), "true".to_string());
                                i += 1;
                            }
                        } else {
                            i += 1;
                        }
                    }
                }
            }
        }
        return EngineInfo {
            engine: "strata".into(),
            service: "strata.service".into(),
            model: "qwen3.8-flash-next-q2_0".into(),
            host: "127.0.0.1".into(),
            port: 8280,
            params,
            config_path: Some(profile.to_string()),
        };
    }

    // llama.cpp: find a running llama-server process
    let out = Command::new("ps").args(["-eo", "pid,comm,cmd"]).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        if line.contains("llama-server") {
            let pid: u32 = line.trim().split_whitespace().next().unwrap_or("0").parse().unwrap_or(0);
            let cmdline = std::fs::read_to_string(format!("/proc/{}/cmdline", pid)).unwrap_or_default();
            let params = parse_cmdline(&cmdline);
            let port = params.get("--port").and_then(|p| p.parse::<u16>().ok()).unwrap_or(8080);
            let model = params.get("-m").cloned().unwrap_or_default();
            return EngineInfo {
                engine: "llama".into(),
                service: "llama-server".into(),
                model,
                host: "127.0.0.1".into(),
                port,
                params,
                config_path: None,
            };
        }
    }

    EngineInfo {
        engine: "none".into(),
        service: "".into(),
        model: "".into(),
        host: "127.0.0.1".into(),
        port: 0,
        params: HashMap::new(),
        config_path: None,
    }
}

/// Detect the llama.cpp instance that is actually running (ignores Strata).
/// Returns the model path and the real flags of the live llama-server process.
pub fn detect_llama() -> EngineInfo {
    let out = Command::new("ps").args(["-eo", "pid,comm,cmd"]).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        if line.contains("llama-server") {
            let pid: u32 = line.trim().split_whitespace().next().unwrap_or("0").parse().unwrap_or(0);
            let cmdline = std::fs::read_to_string(format!("/proc/{}/cmdline", pid)).unwrap_or_default();
            let params = parse_cmdline(&cmdline);
            let port = params.get("--port").and_then(|p| p.parse::<u16>().ok()).unwrap_or(8080);
            let model = params.get("-m").cloned().unwrap_or_default();
            return EngineInfo {
                engine: "llama".into(),
                service: "llama-server".into(),
                model,
                host: "127.0.0.1".into(),
                port,
                params,
                config_path: None,
            };
        }
    }
    EngineInfo { engine: "none".into(), service: "".into(), model: "".into(), host: "127.0.0.1".into(), port: 0, params: HashMap::new(), config_path: None }
}

/// PID of the running llama-server process (0 if none).
pub fn running_llama_pid() -> u32 {
    let out = Command::new("ps").args(["-eo", "pid,comm,cmd"]).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        if line.contains("llama-server") {
            let pid: u32 = line.trim().split_whitespace().next().unwrap_or("0").parse().unwrap_or(0);
            if pid != 0 { return pid; }
        }
    }
    0
}

/// Find the systemd service whose MainPID is the given process, so the sweep
/// can stop the exact instance it is measuring and restore it afterwards.
pub fn service_for_pid(pid: u32) -> Option<String> {
    if pid == 0 { return None; }
    let units = Command::new("systemctl").args(["list-units", "--type=service", "--plain", "--no-pager"]).output().ok()?;
    let text = String::from_utf8_lossy(&units.stdout);
    for line in text.lines() {
        let unit = line.split_whitespace().next()?;
        if !unit.ends_with(".service") { continue; }
        let show = Command::new("systemctl").args(["show", unit, "--property", "MainPID", "--no-pager"]).output().ok()?;
        let s = String::from_utf8_lossy(&show.stdout);
        if s.contains(&format!("MainPID={}", pid)) {
            return Some(unit.to_string());
        }
    }
    None
}

/// Measure decode tok/s for an ollama request with given options.
fn ollama_measure_decode(host: &str, port: u16, model: &str, opts: &HashMap<String, String>) -> f64 {
    let mut o = serde_json::Map::new();
    for (k, v) in opts {
        if let Ok(n) = v.parse::<i64>() { o.insert(k.clone(), serde_json::Value::Number(serde_json::Number::from(n))); }
        else if let Ok(f) = v.parse::<f64>() { o.insert(k.clone(), serde_json::Value::from(f)); }
        else { o.insert(k.clone(), serde_json::Value::from(v.clone())); }
    }
    let filler = "The quick brown fox jumps over the lazy dog. ".repeat(40);
    let body = serde_json::json!({ "model": model, "prompt": filler, "options": o, "stream": false });
    match crate::http::http_post_json(host, port, "/api/generate", &body.to_string(), 60_000) {
        Ok(resp) => {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&resp.body) {
                let eval = v["eval_count"].as_i64().unwrap_or(0);
                let dur = v["eval_duration"].as_i64().unwrap_or(0);
                if dur > 0 { return eval as f64 / (dur as f64 / 1e9); }
            }
            0.0
        }
        Err(_) => 0.0,
    }
}

fn ollama_needle(host: &str, port: u16, model: &str) -> bool {
    let secret = "ZEBRA";
    let filler = "The quick brown fox jumps over the lazy dog. ".repeat(80);
    let prompt = format!("Secret token: {}. {} What is the secret token? Answer with just the token.", secret, filler);
    let body = serde_json::json!({ "model": model, "prompt": prompt, "stream": false });
    match crate::http::http_post_json(host, port, "/api/generate", &body.to_string(), 60_000) {
        Ok(resp) => {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&resp.body) {
                return v["response"].as_str().unwrap_or("").contains(secret);
            }
            false
        }
        Err(_) => false,
    }
}

fn ollama_logic(host: &str, port: u16, model: &str) -> bool {
    let body = serde_json::json!({ "model": model, "prompt": "What is 10 + 5? Answer with only the number.", "stream": false });
    match crate::http::http_post_json(host, port, "/api/generate", &body.to_string(), 60_000) {
        Ok(resp) => {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&resp.body) {
                return v["response"].as_str().unwrap_or("").contains("15");
            }
            false
        }
        Err(_) => false,
    }
}

/// Closed-loop tuning for ollama: same registry, same multi-pass hill climbing.
pub fn tune_ollama(
    model: &str,
    host: &str,
    port: u16,
    base: &HashMap<String, String>,
    candidates: &HashMap<String, Vec<String>>,
    max_passes: usize,
) -> TuneResult {
    let measure = |opts: &HashMap<String, String>| -> (f64, bool, bool) {
        let d = ollama_measure_decode(host, port, model, opts);
        let n = ollama_needle(host, port, model);
        let l = ollama_logic(host, port, model);
        (d, n, l)
    };
    let (base_decode, _, _) = measure(base);
    let mut current = base.clone();
    let mut best_decode = base_decode;
    let mut steps = Vec::new();
    for _ in 0..max_passes {
        let mut improved_this_pass = false;
        for (param, values) in candidates {
            for v in values {
                if current.get(param).map(|c| c == v).unwrap_or(false) { continue; }
                let mut trial = current.clone();
                trial.insert(param.clone(), v.clone());
                let (d, needle, logic) = measure(&trial);
                let improved = needle && logic && d > best_decode;
                steps.push(TuneStep {
                    param: param.clone(),
                    from: current.get(param).cloned().unwrap_or_default(),
                    to: v.clone(),
                    baseline_decode: best_decode,
                    measured_decode: d,
                    improved,
                    needle_pass: needle,
                });
                if improved { best_decode = d; current = trial; improved_this_pass = true; }
            }
        }
        if !improved_this_pass { break; }
    }
    TuneResult { engine: "ollama".into(), baseline_decode: base_decode, baseline_ttft: 0.0, steps, best_params: current, applied: false }
}

/// Closed-loop tuning for Strata: edit the profile args, restart the service,
/// measure, keep improvements. Original profile is backed up to `.agentguard-bak`
/// for rollback. If `apply` is true and an improvement is found, the best
/// configuration is written back to the profile permanently.
pub fn tune_strata(
    profile_path: &str,
    host: &str,
    port: u16,
    model: &str,
    candidates: &HashMap<String, Vec<String>>,
    prompt_tokens: usize,
    max_output: usize,
    max_passes: usize,
    apply: bool,
) -> TuneResult {
    let original = std::fs::read_to_string(profile_path).unwrap_or_default();
    let bak_path = format!("{}.agentguard-bak", profile_path);
    // Always back up the original profile so rollback is possible later.
    std::fs::write(&bak_path, &original).ok();

    let parse_args = |json: &str| -> Vec<String> {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(json) {
            if let Some(a) = v["args"].as_array() {
                return a.iter().map(|x| x.as_str().unwrap_or("").to_string()).collect();
            }
        }
        Vec::new()
    };
    let set_arg = |args: &mut Vec<String>, flag: &str, value: &str| {
        if let Some(pos) = args.iter().position(|a| a == flag) {
            if pos + 1 < args.len() { args[pos + 1] = value.to_string(); }
            else { args.push(value.to_string()); }
        } else {
            args.push(flag.to_string());
            args.push(value.to_string());
        }
    };
    let write_args = |args: &Vec<String>| {
        let mut root: serde_json::Value = serde_json::from_str(&original).unwrap_or(serde_json::json!({}));
        root["args"] = serde_json::Value::from(args.clone());
        std::fs::write(profile_path, serde_json::to_string(&root).unwrap()).ok();
    };
    let restart_service = || {
        let _ = Command::new("sudo").args(["systemctl", "restart", "strata.service"]).output();
    };
    let wait_ready = || -> bool {
        for _ in 0..120 {
            if let Ok(r) = crate::http::http_get(host, port, "/v1/models", 3000) {
                if r.status == 200 { return true; }
            }
            thread::sleep(Duration::from_millis(1000));
        }
        false
    };
    let apply_and_restart = |args: &Vec<String>| {
        write_args(args);
        restart_service();
        wait_ready()
    };
    let measure = |args: &Vec<String>| -> (f64, bool, bool) {
        if !apply_and_restart(args) { return (0.0, false, false); }
        let target = BenchmarkTarget { provider: "strata".into(), host: host.into(), port, path: "/v1/chat/completions".into(), model: model.into() };
        let run = run_benchmark(&target, prompt_tokens, max_output, 90_000);
        let needle = needle_test(host, port, model);
        let logic = logic_test(host, port, model);
        let d = match run { Ok(r) => r.decode_tps.unwrap_or(0.0), Err(_) => 0.0 };
        (d, needle, logic)
    };

    let base_args = parse_args(&original);
    let (base_decode, _, _) = measure(&base_args);
    let mut current = base_args.clone();
    let mut best_decode = base_decode;
    let mut steps = Vec::new();
    for _ in 0..max_passes {
        let mut improved_this_pass = false;
        for (param, values) in candidates {
            for v in values {
                let mut trial = current.clone();
                set_arg(&mut trial, param, v);
                if trial == current { continue; }
                let (d, needle, logic) = measure(&trial);
                let improved = needle && logic && d > best_decode;
                steps.push(TuneStep { param: param.clone(), from: String::new(), to: v.clone(), baseline_decode: best_decode, measured_decode: d, improved, needle_pass: needle });
                if improved { best_decode = d; current = trial; improved_this_pass = true; }
            }
        }
        if !improved_this_pass { break; }
    }

    // Apply or rollback
    if apply && best_decode > base_decode {
        write_args(&current);
        restart_service();
        // Verify the applied config is live
        thread::sleep(Duration::from_secs(3));
        let _ = wait_ready();
        let mut bp = HashMap::new();
        let mut i = 0;
        while i < current.len() {
            if current[i].starts_with('-') {
                bp.insert(current[i].clone(), current.get(i + 1).cloned().unwrap_or_else(|| "true".to_string()));
                i += 2;
            } else { i += 1; }
        }
        TuneResult { engine: "strata".into(), baseline_decode: base_decode, baseline_ttft: 0.0, steps, best_params: bp, applied: true }
    } else {
        // Restore original profile and restart
        std::fs::write(profile_path, &original).ok();
        restart_service();
        let _ = wait_ready();
        let mut bp = HashMap::new();
        let mut i = 0;
        while i < current.len() {
            if current[i].starts_with('-') {
                bp.insert(current[i].clone(), current.get(i + 1).cloned().unwrap_or_else(|| "true".to_string()));
                i += 2;
            } else { i += 1; }
        }
        TuneResult { engine: "strata".into(), baseline_decode: base_decode, baseline_ttft: 0.0, steps, best_params: bp, applied: false }
    }
}

/// Roll back a previously applied Strata tune: restore the `.agentguard-bak`
/// profile and restart the service.
pub fn rollback_strata(profile_path: &str, host: &str, port: u16) -> bool {
    let bak_path = format!("{}.agentguard-bak", profile_path);
    let original = match std::fs::read_to_string(&bak_path) {
        Ok(s) => s,
        Err(_) => return false,
    };
    std::fs::write(profile_path, &original).ok();
    let _ = Command::new("sudo").args(["systemctl", "restart", "strata.service"]).output();
    for _ in 0..120 {
        if let Ok(r) = crate::http::http_get(host, port, "/v1/models", 3000) {
            if r.status == 200 { return true; }
        }
        thread::sleep(Duration::from_millis(1000));
    }
    false
}

/// Needle-in-a-Haystack correctness test against the endpoint.
pub fn needle_test(host: &str, port: u16, model: &str) -> bool {
    let secret = "ZEBRA";
    let filler = "The quick brown fox jumps over the lazy dog. ".repeat(80);
    let prompt = format!("Secret token: {}. {} What is the secret token? Answer with just the token.", secret, filler);
    let body = serde_json::json!({
        "model": model,
        "messages": [{"role": "user", "content": prompt}],
        "max_tokens": 20,
    });
    match crate::http::http_post_json(host, port, "/v1/chat/completions", &body.to_string(), 30_000) {
        Ok(resp) => {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&resp.body) {
                let content = v["choices"][0]["message"]["content"].as_str().unwrap_or("");
                return content.contains(secret);
            }
            false
        }
        Err(_) => false,
    }
}

/// Simple logic/arithmetic test.
pub fn logic_test(host: &str, port: u16, model: &str) -> bool {
    let body = serde_json::json!({
        "model": model,
        "messages": [{"role": "user", "content": "What is 10 + 5? Answer with only the number."}],
        "max_tokens": 20,
    });
    match crate::http::http_post_json(host, port, "/v1/chat/completions", &body.to_string(), 30_000) {
        Ok(resp) => {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&resp.body) {
                let content = v["choices"][0]["message"]["content"].as_str().unwrap_or("");
                return content.contains("15");
            }
            false
        }
        Err(_) => false,
    }
}

/// Run the closed-loop tuning for a llama.cpp instance we control.
/// `base_params` is the fixed basis; `candidates` lists params to try with values.
pub fn tune_llama(
    model: &str,
    port: u16,
    base_params: &HashMap<String, String>,
    candidates: &HashMap<String, Vec<String>>,
    prompt_tokens: usize,
    max_output: usize,
    gpu: &str,
    max_passes: usize,
) -> TuneResult {
    let spawn = |params: &HashMap<String, String>| -> Option<std::process::Child> {
        let mut cmd = Command::new("llama-server");
        cmd.arg("-m").arg(model);
        cmd.arg("--host").arg("127.0.0.1").arg("--port").arg(port.to_string());
        // Pin the sweep to a specific GPU so it never drifts off the target card.
        cmd.env("CUDA_VISIBLE_DEVICES", gpu);
        cmd.env("CUDA_DEVICE_ORDER", "PCI_BUS_ID");
        for (k, v) in params {
            if v == "true" {
                cmd.arg(k);
            } else if v == "false" {
                // boolean negation: --flag -> --no-flag
                if k.starts_with("--") {
                    cmd.arg(format!("--no-{}", k.trim_start_matches("--")));
                }
            } else {
                cmd.arg(k).arg(v);
            }
        }
        cmd.spawn().ok()
    };
    let wait_ready = || -> bool {
        for _ in 0..120 {
            if let Ok(r) = crate::http::http_get("127.0.0.1", port, "/v1/models", 2000) {
                if r.status == 200 { return true; }
            }
            thread::sleep(Duration::from_millis(500));
        }
        false
    };
    let measure = |params: &HashMap<String, String>| -> (f64, f64, bool, bool) {
        let Some(mut child) = spawn(params) else { return (0.0, 0.0, false, false); };
        if !wait_ready() {
            let _ = child.kill(); let _ = child.wait();
            return (0.0, 0.0, false, false);
        }
        let target = BenchmarkTarget { provider: "llama".into(), host: "127.0.0.1".into(), port, path: "/v1/chat/completions".into(), model: model.into() };
        let run = run_benchmark(&target, prompt_tokens, max_output, 60_000);
        let needle = needle_test("127.0.0.1", port, model);
        let logic = logic_test("127.0.0.1", port, model);
        let _ = child.kill(); let _ = child.wait();
        match run {
            Ok(r) => (r.decode_tps.unwrap_or(0.0), r.ttft_ms.unwrap_or(0.0), needle, logic),
            Err(_) => (0.0, 0.0, false, false),
        }
    };

    let (base_decode, base_ttft, _, _) = measure(base_params);
    let mut current = base_params.clone();
    let mut best_decode = base_decode;
    let mut steps = Vec::new();

    // Multi-pass hill climbing: keep searching across passes until no further
    // improvement is found. Does NOT stop at the first improvement.
    for pass in 0..max_passes {
        let mut improved_this_pass = false;
        for (param, values) in candidates {
            for v in values {
                if current.get(param).map(|c| c == v).unwrap_or(false) {
                    continue; // already the current value
                }
                let mut trial = current.clone();
                trial.insert(param.clone(), v.clone());
                let (d, _, needle, logic) = measure(&trial);
                let improved = needle && logic && d > best_decode;
                steps.push(TuneStep {
                    param: param.clone(),
                    from: current.get(param).cloned().unwrap_or_default(),
                    to: v.clone(),
                    baseline_decode: best_decode,
                    measured_decode: d,
                    improved,
                    needle_pass: needle,
                });
                if improved {
                    best_decode = d;
                    current = trial;
                    improved_this_pass = true;
                }
            }
        }
        if !improved_this_pass {
            break; // no gain in a full pass -> converged
        }
        let _ = pass;
    }

    TuneResult {
        engine: "llama".into(),
        baseline_decode: base_decode,
        baseline_ttft: base_ttft,
        steps,
        best_params: current,
        applied: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn parse_cmdline_flags() {
        let cmd = "llama-server\0-m\0model.gguf\0--ctx-size\04096\0-ngl\099\0--no-mmap\0";
        let m = parse_cmdline(cmd);
        assert_eq!(m.get("-m"), Some(&"model.gguf".to_string()));
        assert_eq!(m.get("--ctx-size"), Some(&"4096".to_string()));
        assert_eq!(m.get("--no-mmap"), Some(&"true".to_string()));
    }

    fn mock_server(content: &str) -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let body = format!("{{\"choices\":[{{\"message\":{{\"content\":\"{}\"}}}}]}}", content);
        std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf);
            sock.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{}", body).as_bytes()).unwrap();
        });
        port
    }

    #[test]
    fn needle_test_passes_on_correct_token() {
        let port = mock_server("ZEBRA ist das Token");
        assert!(needle_test("127.0.0.1", port, "x"));
    }

    #[test]
    fn logic_test_passes_on_correct_number() {
        let port = mock_server("15");
        assert!(logic_test("127.0.0.1", port, "x"));
    }

    #[test]
    fn logic_test_fails_on_wrong_answer() {
        let port = mock_server("42");
        assert!(!logic_test("127.0.0.1", port, "x"));
    }
}
