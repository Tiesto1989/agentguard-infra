//! Closed-Loop Tuning Engine.
//! Basis = bestehendes Setting (fix). Parameter schrittweise ergänzen/entfernen/fein-tunen,
//! jeweils nachmessen. Übernahme nur bei nachweislich besserer Messung + bestehender Logik-Tests.
//! Engines: Strata, llama.cpp, Ollama.

use crate::benchmark::{run_benchmark, run_stress_benchmark, BenchmarkTarget};
use crate::transaction::{self, Transaction};
use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;
use serde::{Deserialize, Serialize};

/// S3-Apply-Loop: explizite Freigabe pro Service-Restart.
/// Nur hier gelistete Dienste dürfen von Tune-Läufen gestoppt/neugestartet
/// werden; der Abgleich ignoriert die `.service`-Suffix-Unterschiede
/// ("strata" == "strata.service"). Ohne Freigabe: kein Restart, keine Messung.
#[derive(Debug, Clone, Default)]
pub struct RestartPolicy {
    pub approved: Vec<String>,
}

fn normalize_service(s: &str) -> String {
    s.trim().trim_end_matches(".service").to_string()
}

impl RestartPolicy {
    pub fn new(approved: &[String]) -> Self {
        Self { approved: approved.to_vec() }
    }

    pub fn allows(&self, service: &str) -> bool {
        let want = normalize_service(service);
        !want.is_empty() && self.approved.iter().any(|a| normalize_service(a) == want)
    }

    /// Ablehnungsmeldung: Dienste werden nur nach expliziter Freigabe neu gestartet.
    pub fn denial(&self, service: &str) -> String {
        format!(
            "Service-Restart von {service} nicht freigegeben. AgentGuard stoppt/startet Dienste nur nach expliziter Freigabe — z. B.: --approve-restart {service}"
        )
    }
}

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
    pub logic_pass: bool,
    /// F3: Menschlich lesbare Erklärung (Was tut der Parameter, was wurde
    /// gemessen, warum übernommen/verworfen) — für Nicht-Experten.
    #[serde(default)]
    pub why: String,
    /// A (09.12.): Prefill-Durchsatz dieses Versuchs (tok/s; 0 = nicht gemessen).
    #[serde(default)]
    pub measured_prefill: f64,
    /// A (09.12.): Time-to-First-Token dieses Versuchs (ms; 0 = nicht gemessen).
    #[serde(default)]
    pub ttft_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TuneResult {
    pub engine: String,
    pub baseline_decode: f64,
    /// A (09.12.): tatsächlich gemessene Baseline-TTFT (ms). Vorher hardcodierte 0.0
    /// im strata-Pfad — der Benchmark liefert den Wert seit jeher mit.
    pub baseline_ttft: f64,
    /// A (09.12.): Baseline-Prefill-Durchsatz (tok/s; 0 = nicht gemessen).
    #[serde(default)]
    pub baseline_prefill: f64,
    pub steps: Vec<TuneStep>,
    pub best_params: HashMap<String, String>,
    pub applied: bool,
    /// Anzahl durchgeführter Service-Restarts während des Laufs (strata-Sweep).
    #[serde(default)]
    pub restarts: u32,
    /// F3: Ein-Absatz-Zusammenfassungskarte für Nicht-Experten (auch im JSON).
    #[serde(default)]
    pub summary_card: String,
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
    // Strata: systemd-Unit ODER Standalone-/Handover-Prozess
    // (`strata.py serve --profile X`). Die Prozess-Suche deckt beide Formen ab;
    // Profil und Model-ID kommen aus der laufenden Instanz, nicht hartkodiert.
    let sp = running_strata_process();
    let unit_active = Command::new("systemctl")
        .args(["is-active", "strata.service"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "active")
        .unwrap_or(false);
    if sp.is_some() || unit_active {
        let profile = sp.as_ref().map(|s| s.profile.clone()).unwrap_or_default();
        let params = profile_params(&profile);
        // Model-ID vom lebenden Endpoint — maßgeblich für Benchmarks.
        let model = crate::http::http_get("127.0.0.1", 8280, "/v1/models", 5000)
            .ok()
            .and_then(|r| serde_json::from_str::<serde_json::Value>(&r.body).ok())
            .and_then(|v| v["data"][0]["id"].as_str().map(|s| s.to_string()))
            .unwrap_or_default();
        return EngineInfo {
            engine: "strata".into(),
            service: "strata.service".into(),
            model,
            host: "127.0.0.1".into(),
            port: 8280,
            params,
            config_path: if profile.is_empty() { None } else { Some(profile) },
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

/// Laufende strata-Instanz: systemd-Unit ODER Standalone-Prozess
/// (`strata.py serve --profile X`, z. B. per Handover aus dem
/// Terminal-Launcher gestartet — dann ohne Unit und ohne --host/--port).
#[derive(Debug, Clone)]
pub struct StrataProcess {
    pub pid: u32,
    pub profile: String,
    /// Original_argv aus /proc/<pid>/cmdline — Basis für Standalone-Restarts.
    pub argv: Vec<String>,
    /// Besitzer-UID des Prozesses (für Neustarts unter fremdem User).
    pub uid: u32,
}

/// Gehört diese cmdline zu einem strata-`serve`-Prozess? Liefert argv wenn ja.
fn parse_strata_argv(cmdline: &str) -> Option<Vec<String>> {
    let argv: Vec<String> = cmdline
        .split('\0')
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let has_serve = argv.iter().any(|a| a == "serve");
    let is_strata = argv.iter().any(|a| a == "strata.py" || a.ends_with("/strata.py"));
    if has_serve && is_strata {
        Some(argv)
    } else {
        None
    }
}

/// UID eines Prozesses (Uid-Zeile aus /proc/<pid>/status), 0 wenn unbekannt.
fn proc_uid(pid: u32) -> u32 {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("Uid:") {
            return rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
        }
    }
    0
}

/// Finde einen laufenden strata-`serve`-Prozess (Unit-unabhängig: deckt auch
/// Standalone/Handover-Betrieb ab, seit dem die Unit nicht mehr gestartet ist).
pub fn running_strata_process() -> Option<StrataProcess> {
    let out = Command::new("ps").args(["-eo", "pid="]).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let pid: u32 = match line.trim().parse() {
            Ok(p) if p > 1 => p,
            _ => continue,
        };
        let cmdline = std::fs::read_to_string(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        let argv = match parse_strata_argv(&cmdline) {
            Some(a) => a,
            None => continue,
        };
        let profile = argv
            .iter()
            .position(|a| a == "--profile")
            .and_then(|i| argv.get(i + 1))
            .cloned()
            .unwrap_or_default();
        let uid = proc_uid(pid);
        return Some(StrataProcess { pid, profile, argv, uid });
    }
    None
}

/// `args`-Array eines strata-Profil-JSON als Parameter-Map extrahieren.
pub fn profile_params(profile_path: &str) -> HashMap<String, String> {
    let mut params = HashMap::new();
    let Ok(s) = std::fs::read_to_string(profile_path) else { return params };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) else { return params };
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
    params
}

/// strata neu starten — dreistufige Strategie. Das RestartPolicy-Gate bleibt
/// beim Aufrufer (VOR Side Effects):
///
/// 1. `AGENTGUARD_STRATA_RESTART_CMD`: Shell-Kommando wird 1:1 ausgeführt
///    (Override für User/Agenten, die strata selbst verwalten).
/// 2. `strata.service` aktiv: `sudo systemctl restart strata.service`.
/// 3. Standalone (z. B. Terminal-Launcher-Handover, Unit inaktiv): Engine-
///    Kinder + Control-Prozess mit SIGTERM (notfalls SIGKILL) beenden und mit
///    dem Original-argv neu starten — detached (neue Session) und als
///    ursprünglicher User.
///
/// Der Aufrufer bleibt für wait_ready zuständig (ein 35B-Modell kann Minuten
/// zum Laden brauchen).
pub fn restart_strata_service() -> Result<(), String> {
    // 1) Expliziter Override gewinnt über alles.
    if let Ok(cmd) = std::env::var("AGENTGUARD_STRATA_RESTART_CMD") {
        if !cmd.trim().is_empty() {
            let st = Command::new("sh")
                .args(["-c", cmd.trim()])
                .status()
                .map_err(|e| format!("AGENTGUARD_STRATA_RESTART_CMD: {e}"))?;
            return if st.success() {
                Ok(())
            } else {
                Err(format!("restart command failed (exit {:?})", st.code()))
            };
        }
    }
    // 2) Konventioneller Pfad: systemd-Unit.
    let unit_active = Command::new("systemctl")
        .args(["is-active", "strata.service"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "active")
        .unwrap_or(false);
    if unit_active {
        let _ = Command::new("sudo")
            .args(["systemctl", "restart", "strata.service"])
            .output();
        return Ok(());
    }
    // 3) Standalone: Kinder + Control töten, mit Original-argv neu starten.
    let proc = running_strata_process().ok_or_else(|| {
        "strata läuft nicht (weder strata.service noch ein Standalone-`strata.py serve`-Prozess)".to_string()
    })?;
    let children: Vec<u32> = Command::new("ps")
        .args(["-eo", "pid=,ppid="])
        .output()
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter_map(|l| {
                    let mut f = l.split_whitespace();
                    let pid: u32 = f.next()?.parse().ok()?;
                    let ppid: u32 = f.next()?.parse().ok()?;
                    if ppid == proc.pid { Some(pid) } else { None }
                })
                .collect()
        })
        .unwrap_or_default();
    let send = |sig: &str, pid: u32| {
        let pid_str = pid.to_string();
        let _ = Command::new("kill").args(["-s", sig, pid_str.as_str()]).output();
    };
    for c in &children {
        send("TERM", *c);
    }
    send("TERM", proc.pid);
    let mut gone = false;
    for _ in 0..30 {
        thread::sleep(Duration::from_secs(1));
        if !std::path::Path::new(&format!("/proc/{}", proc.pid)).exists() {
            gone = true;
            break;
        }
    }
    if !gone {
        for c in &children {
            send("KILL", *c);
        }
        send("KILL", proc.pid);
        thread::sleep(Duration::from_secs(2));
    }
    // Respawn: Original-argv, detached, als ursprünglicher User (falls abweichend).
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    let log_dir = format!("{home}/.local/state/agentguard");
    std::fs::create_dir_all(&log_dir).ok();
    let log_path = format!("{log_dir}/strata-respawn.log");
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|e| format!("respawn log {log_path}: {e}"))?;
    let out = log.try_clone().map_err(|e| format!("respawn log clone: {e}"))?;
    let argv = proc.argv.clone();
    let me = proc_uid(std::process::id());
    let mut cmd;
    if me == 0 && proc.uid != 0 {
        // Als root laufend: unter dem ursprünglichen User neu starten
        // (GPU-Zugriff, Datei-Besitz).
        let uid_arg = format!("#{}", proc.uid);
        cmd = Command::new("sudo");
        cmd.args(["-u", uid_arg.as_str(), "--", argv[0].as_str()]);
        cmd.args(&argv[1..]);
    } else if me != proc.uid {
        return Err(format!(
            "kann strata nicht neu starten: laufe als UID {me}, Prozess gehört UID {}",
            proc.uid
        ));
    } else {
        cmd = Command::new(&argv[0]);
        cmd.args(&argv[1..]);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(log));
    if let Ok(cwd) = std::fs::read_link(format!("/proc/{}/cwd", proc.pid)) {
        cmd.current_dir(cwd);
    }
    cmd.spawn()
        .map_err(|e| format!("strata respawn ({}): {e}", argv[0]))?;
    Ok(())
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
/// Runtime-Messung ohne Config-Datei; `log_path` schreibt einen synthetischen
/// Audit-Eintrag ins Transaktions-Log (S3).
pub fn tune_ollama(
    model: &str,
    host: &str,
    port: u16,
    base: &HashMap<String, String>,
    candidates: &HashMap<String, Vec<String>>,
    max_passes: usize,
    log_path: Option<&str>,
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
                    logic_pass: logic,
                    why: String::new(),
                    measured_prefill: 0.0,
                    ttft_ms: 0.0,
                });
                if improved { best_decode = d; current = trial; improved_this_pass = true; }
            }
        }
        if !improved_this_pass { break; }
    }
    record_runtime_run(log_path, "ollama", "ollama:runtime-options", base, &current, base_decode, best_decode, steps.len());
    TuneResult { engine: "ollama".into(), baseline_decode: base_decode, baseline_ttft: 0.0, baseline_prefill: 0.0, steps, best_params: current, applied: false, restarts: 0, summary_card: String::new() }
}

/// Closed-loop tuning for Strata (S3-Apply-Loop): Snapshot -> messen -> anwenden ->
/// verify/rollback -> Audit-Log. Original profile is backed up to `.agentguard-bak`
/// for rollback. If `apply` is true and an improvement is found, the best
/// configuration is written back to the profile permanently.
/// Jeder Service-Restart braucht explizite Freigabe (`RestartPolicy`) —
/// strata.service (geschützte Unit) wird niemals ohne sie neu gestartet.
///
/// Launcher-Keys, die einfache Top-Level-Strings im Strata-Profil sind
/// (verifiziert am Live-Profil: effort, thinking, drafting). `vision` ist
/// bewusst NICHT dabei: Strata-Vision braucht einen mmproj-Abschnitt über den
/// Picture-Flow — kein einfacher Pin (bekanntes Limit v1.2).
const LAUNCHER_PIN_KEYS: &[&str] = &["effort", "thinking", "drafting"];

/// Setzt ein Flag im Argument-Vektor. Strata-Bare-Bool-Flags (engine 0.1.73:
/// `--no-ple`, `--kv-grow`, `--mmap-experts` … nehmen KEINEN Wert):
/// "true" -> Flag allein, "false" -> Flag (und verwaister Wert) entfernt.
/// Alles andere -> Flag + Wert. Robuster als die alte Closure: ein Wert wird
/// nie über ein benachbartes Flag geschrieben, und fehlende Werte werden
/// eingefügt statt ans Ende gehängt.
pub fn set_arg(args: &mut Vec<String>, flag: &str, value: &str) {
    if value == "true" {
        if !args.iter().any(|a| a == flag) {
            args.push(flag.to_string());
        }
        return;
    }
    if value == "false" {
        if let Some(pos) = args.iter().position(|a| a == flag) {
            args.remove(pos);
            // Verwaisten Wert entfernen, wenn das Flag vorher als
            // flag+value stand (Alt-Schreibweise von AgentGuard < v1.2).
            if pos < args.len() && !args[pos].starts_with('-') {
                args.remove(pos);
            }
        }
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == flag) {
        if pos + 1 < args.len() && !args[pos + 1].starts_with('-') {
            args[pos + 1] = value.to_string();
        } else {
            args.insert(pos + 1, value.to_string());
        }
    } else {
        args.push(flag.to_string());
        args.push(value.to_string());
    }
}

/// F4: Teilt Pins in Engine-Argumente (Registry-Flags) und Launcher-Keys
/// (Profil-Top-Level). Unbekannte Flags -> Err VOR jeglichen Side Effects
/// (kein Teilleuf mit kaputten Pins).
/// Ergebnis: (Engine-Flags als (flag, wert)-Paare, Launcher-Keys).
type PreparedPins = (Vec<(String, String)>, HashMap<String, String>);

pub fn prepare_pins(pins: &HashMap<String, String>) -> Result<PreparedPins, String> {
    let registry = crate::params::params_for("strata");
    let mut engine_pins = Vec::new();
    let mut launcher_pins = HashMap::new();
    for (flag, value) in pins {
        let key = flag.strip_prefix("--")
            .ok_or_else(|| format!("Pin '{flag}' muss als Flag angegeben werden (--flag=wert)"))?;
        if key == "vision" || key == "image" {
            return Err("Pin 'vision': Strata-Vision braucht einen mmproj-Abschnitt (Strata Picture-Flow) — als einfacher Pin nichtstellbar (bekanntes Limit v1.2; Context/effort/thinking gehen als Pin).".into());
        }
        if registry.iter().any(|p| p.flag == *flag) {
            engine_pins.push((flag.clone(), value.clone()));
        } else if LAUNCHER_PIN_KEYS.contains(&key) {
            launcher_pins.insert(key.to_string(), value.clone());
        } else {
            return Err(format!("Pin {flag} ist kein bekanntes Strata-Flag. Tunebare Flags: `agentguard params --engine strata`."));
        }
    }
    Ok((engine_pins, launcher_pins))
}

/// A (09.12.): Prefill-Kontext für den Why-Text — (gemessene tok/s, beste
/// tok/s, TTFT ms). `None` = nicht gemessen (llama.cpp/ollama-Pfad oder
/// Messausfall).
type PrefillInfo = Option<(f64, f64, f64)>;

/// A (09.12.): Prefill-bewusste Verbesserungs-Entscheidung für den strata-Sweep.
/// Ein Trial gilt als verbessert, wenn:
///   • Decode strikt schneller als der aktuelle Bestwert (Bestandsregel), ODER
///   • Decode nahezu neutral (≥ 98 % des Bestwerts) UND Prefill mindestens
///     10 % schneller als der aktuelle Prefill-Bestwert.
/// Begründung: `--prefill` steuert primär die Prompt-Verarbeitungsgeschwindigkeit
/// (TTFT); eine rein decode-basierte Regel würde echte Prefill-Gewinne verwerfen.
pub fn prefill_aware_improved(d: f64, best_d: f64, pf: f64, best_pf: f64) -> bool {
    prefill_aware_improved_gain(d, best_d, pf, best_pf, ADOPTION_MIN_GAIN)
}

/// A (09.12.) + F-B (09.12.): Decode-Übernahme zählt nur über der Noise-Floor
/// (min_gain) — bloßes `d > best_d` lieferte Fake-Gewinne aus ±20 %-Einmalmess-
/// Rauschen (Full-Run 151 Trials am 09.12.: 0 verifizierte Gewinne). Prefill-
/// Zweig unverändert (Decode ≥ 98 % Bestwert UND Prefill > 110 % Prefill-Best).
pub fn prefill_aware_improved_gain(d: f64, best_d: f64, pf: f64, best_pf: f64, min_gain: f64) -> bool {
    if d > best_d * (1.0 + min_gain) { return true; }
    pf > 0.0 && best_pf > 0.0 && d >= best_d * 0.98 && pf > best_pf * 1.10
}

/// F-B (09.12.): minimale Decode-Gewinn-Schwelle für automatische Übernahme
/// (5 % — Noise-Floor aus Head-to-Head-Messungen: ±20 % Streuung je Lauf).
pub const ADOPTION_MIN_GAIN: f64 = 0.05;

/// F-B (09.12.): Anzahl Stress-Benchmarks pro Trial/Baseline auf derselben
/// Instanz. Erster Lauf nach Load = Warm-up (Cold-Start-Effekt belegt
/// 09.12.: ~122–127 vs. warm ~160–172 tok/s); Median über 3 Läufe ist robust.
pub const MEASURE_REPEATS: usize = 3;

/// Strata-Config-Key für das MTP-Spec-Fenster (Control-Layer:
/// qwen4_family.MTP_SPEC_CONFIG_KEY). Serve STRIPPT `--spec` aus den args und
/// setzt das Feld neu — Spec-Tuning wirkt nur, wenn das Feld mitgeschrieben wird.
pub const MTP_SPEC_CONFIG_KEY: &str = "qwen4_mtp_spec";

/// F-B (09.12.): Median der gültigen (> 0) Messungen; Messausfälle (0.0) fallen
/// raus. Leer → 0.0.
pub fn median_of(vals: &[f64]) -> f64 {
    let mut v: Vec<f64> = vals.iter().copied().filter(|x| *x > 0.0).collect();
    if v.is_empty() { return 0.0; }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = v.len();
    if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
}

/// F-B (09.12.): Qualitäts-Gate über Multiple Läufe — needle/logik müssen in
/// der Mehrheit (≥ ceil(n/2)) treffen; isolierte Sample-Ausreißer verwerfen
/// keinen Trial.
pub fn quality_majority(needle: &[bool], logic: &[bool]) -> (bool, bool) {
    let n = needle.len().max(logic.len());
    if n == 0 { return (false, false); }
    let need = n.div_ceil(2);
    let np = needle.iter().filter(|b| **b).count();
    let lp = logic.iter().filter(|b| **b).count();
    (np >= need, lp >= need)
}

/// Fix1 (09.12.): Spec-Sync — schreibt den Config-Key `qwen4_mtp_spec` mit,
/// sobald `--spec` in den args steht. Ohne ihn sind Spec-Trials Placebos
/// (Control-Layer strippt spec aus args und nimmt das Feld; belegt 09.12.:
/// args `--spec 4` → Engine-Cmdline `--spec 3`).
pub fn sync_spec_field(root: &mut serde_json::Value, args: &[String]) {
    if let Some(sv) = arg_value(args, "--spec") {
        if let Ok(n) = sv.trim().parse::<i64>() {
            root[MTP_SPEC_CONFIG_KEY] = serde_json::Value::from(n);
        }
    }
}

/// F3: Menschlich lesbare Erklärung pro Messschritt (Deutsch, Nicht-Experten-
/// Ton): Was der Parameter tut, was gemessen wurde, warum übernommen/verworfen.
/// 9 Argumente = ein kohärenter Messdatensatz (Param + Messwerte + Gates +
/// Prefill-Kontext); Struct-Umbau würde nur Call-Sites optsprengen — allow mit Begründung.
#[allow(clippy::too_many_arguments)]
fn build_why(meanings: &HashMap<String, String>, param: &str, to: &str, baseline: f64, measured: f64, needle: bool, logic: bool, improved: bool, prefill: PrefillInfo) -> String {
    let meaning = meanings.get(param).map(|s| s.as_str()).unwrap_or("(keine Beschreibung registriert)");
    let mut s = format!("WAS: {param}={to} — {meaning}\n");
    s.push_str(&format!("MESSWERT: {:.1} tok/s Decode (bisheriger Bestwert: {:.1} tok/s).\n", measured, baseline));
    if let Some((pf, best_pf, ttft)) = prefill.filter(|(pf, ..)| *pf > 0.0) {
        s.push_str(&format!("PREFILL: {:.0} tok/s (TTFT {:.0} ms) — bisheriger Prefill-Bestwert: {:.0} tok/s.\n", pf, ttft, best_pf));
    }
    if measured <= 0.0 {
        s.push_str("AUSFALL: Der Service kam nicht hoch oder der Benchmark ist fehlgeschlagen — Schritt wertlos.\n");
        return s;
    }
    if !needle {
        s.push_str("QUALITÄT: Needle-Test in beiden Messungen fehlgeschlagen — das Modell findet versteckte Informationen nicht zuverlässig.\n");
    }
    if !logic {
        s.push_str("QUALITÄT: Logik-Test fehlgeschlagen — Arithmetik-Prüfung nicht bestanden.\n");
    }
    if improved {
        let gain = measured - baseline;
        let pct = if baseline > 0.0 { (measured / baseline - 1.0) * 100.0 } else { 0.0 };
        if measured > baseline {
            s.push_str(&format!("ENTSCHIED: Übernommen — {gain:+.1} tok/s ({pct:+.0} %) schneller als der bisherige Bestwert, Qualitäts-Tests bestanden.\n"));
        } else if let Some((pf, best_pf, _)) = prefill.filter(|(pf, best_pf, ..)| *pf > *best_pf) {
            let ppct = if best_pf > 0.0 { (pf / best_pf - 1.0) * 100.0 } else { 0.0 };
            s.push_str(&format!("ENTSCHIED: Übernommen — Decode neutral ({measured:.1} vs. {baseline:.1} tok/s), aber Prefill {pf:.0} tok/s ist {ppct:+.0} % schneller als der bisherige Bestwert ({best_pf:.0} tok/s). Qualitäts-Tests bestanden.\n"));
        } else {
            s.push_str(&format!("ENTSCHIED: Übernommen — {gain:+.1} tok/s ({pct:+.0} %) vs. bisheriger Bestwert, Qualitäts-Tests bestanden.\n"));
        }
    } else if needle && logic {
        if let Some((pf, best_pf, _)) = prefill {
            s.push_str(&format!("ENTSCHIED: Verworfen — Decode nicht schneller als der bisherige Bestwert (Prefill {pf:.0} vs. {best_pf:.0} tok/s).\n"));
        } else {
            s.push_str("ENTSCHIED: Verworfen — nicht schneller als der bisherige Bestwert.\n");
        }
    } else {
        s.push_str("ENTSCHIED: Verworfen — Qualitäts-Tests nicht bestanden (Geschwindigkeit zählt nur bei bestandener Needle-/Logik-Prüfung).\n");
    }
    s
}

/// F3: Zusammenfassungskarte in einem Absatz für Nicht-Experten — Was wurde
/// gemessen, was wurde übernommen, was bringt es (auch als JSON `summary_card`).
fn build_summary_card(base: f64, best: f64, steps: &[TuneStep], applied: bool, restarts: u32, pins: &HashMap<String, String>) -> String {
    let mut s = String::new();
    s.push_str("AGENTGUARD-TUNING-ZUSAMMENFASSUNG\n");
    s.push_str(&format!("Gemessene Decode-Rate: Baseline {base:.1} tok/s -> Bestwert {best:.1} tok/s"));
    if base > 0.0 {
        s.push_str(&format!(" ({:+.1} %)", (best / base - 1.0) * 100.0));
    }
    s.push('\n');
    let wins: Vec<&TuneStep> = steps.iter().filter(|st| st.improved).collect();
    if wins.is_empty() {
        s.push_str("Kein Parameter hat Baseline plus Qualitäts-Tests (Needle/Logik) verbessert.\n");
    } else {
        s.push_str(&format!("Übernommene Verbesserungen ({}):\n", wins.len()));
        for w in wins.iter().take(5) {
            s.push_str(&format!("  - {}={}: {:.1} tok/s\n", w.param, w.to, w.measured_decode));
        }
    }
    if !pins.is_empty() {
        let mut p: Vec<String> = pins.iter().map(|(k, v)| format!("{k}={v}")).collect();
        p.sort();
        s.push_str(&format!("Feste Vorgaben (Pins, wurden nieangerührt): {}\n", p.join(", ")));
    }
    s.push_str(&format!(
        "Status: {}. {} Service-Neustarts.\n",
        if applied { "Verbesserung übernommen" } else { "Profil unverändert gelassen (keine echte Verbesserung)" },
        restarts
    ));
    s.push_str("Alle Messschritte mit Begründung stehen im JSON-Feld `steps[].why`.\n");
    s
}

/// Erster Wert eines Flags in geparsten Argumenten (KV-Downgrade-Regel).
fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1).cloned())
}

/// Klassifizierer (Björn 08.12., revidiert): Fällt der `--kv`-Kandidat unter
/// int8-Präzision (q4_0; k8v4 mit Q4_0-V-Anteil)? Sub-int8-KV wird weiter
/// GEMESSEN, aber ein Speed-Gewinn dort ist ein Qualitäts-Trade-off und wird
/// nicht automatisch als Verbesserung angewendet — Begründung + Entscheidung
/// beim Nutzer (--require).
pub fn kv_sub_int8_downgrade(candidate: &str, current_kv: Option<&str>) -> bool {
    let c = crate::params::kv_precision_rank(candidate);
    let cur = current_kv.map(crate::params::kv_precision_rank).unwrap_or(1);
    c < 1 && c < cur
}

/// 1.2.1 (Björn 09.12., lockert die Regel vom 08.12.): KV-Trade-off ist eine
/// Nutzerentscheidung, kein Hartblock. Wird nur für Sub-int8-Kandidaten mit
/// messbarer Wirkung aufgerufen. Mit --allow-kv-tradeoff: Übernahme, wenn
/// Needle+Logik passen und echter Decode-Gewinn (> Noise-Floor) da ist.
/// Ohne Flag: nur Vorschlag mit konkreten Zahlen.
pub fn kv_tradeoff_decision(candidate: &str, allow: bool, needle: bool, logic: bool, d: f64, best_d: f64) -> (bool, String) {
    let mem_note = match candidate {
        "k8v4" => "k8v4 = INT8 K + rotiertes Q4_0 V (816 B/cell vs int8 1056, ≈ −23 % KV-Speicher)".to_string(),
        "q4_0" | "q4" => "q4_0 = rotierte 4-bit K/V (≈ −50 % KV-Speicher)".to_string(),
        other => format!("{other} = KV-Variante unter int8 (Trade-off: Präzision gegen Speicher)"),
    };
    if allow && needle && logic && d > best_d * (1.0 + ADOPTION_MIN_GAIN) {
        return (true, format!(
            "Gemessen: --kv {candidate} = {d:.1} tok/s (Baseline {best_d:.1}, Needle ok, Logik ok) — übernommen via --allow-kv-tradeoff. {mem_note} → mehr Spielraum für größere Kontextfenster (z. B. 256k–512k). Trade-off: 4-bit-Anteil kann bei sehr langem Kontext leicht unpräziser sein."
        ));
    }
    (false, format!(
        "Gemessen: --kv {candidate} = {d:.1} tok/s (Baseline {best_d:.1}, Needle {}, Logik {}) — Vorschlag, nicht angewendet: {mem_note}, ergibt mehr Spielraum für größere Kontextfenster (z. B. 256k–512k). Trade-off: 4-bit-Anteil, leichte Präzisionsverluste bei sehr langem Kontext möglich. Entscheidung beim Nutzer: --require --kv={candidate} übernimmt, oder --allow-kv-tradeoff für automatische Übernahme bei bestandenen Gates.",
        if needle { "ok" } else { "FAIL" }, if logic { "ok" } else { "FAIL" }
    ))
}

/// 1.2.1: Kontext-Guard — Kandidat ist kleiner als der aktuelle Profilwert.
/// Sprossen unter dem aktuellen Fenster werden gemessen (Daten für die
/// Decken-Advisory), aber nie automatisch übernommen: kleinerer Kontext =
/// Trunkierungs-Risiko im echten Arbeitsbetrieb.
pub fn context_downgrade(candidate: &str, current: Option<&str>) -> bool {
    match (candidate.parse::<u64>().ok(), current.and_then(|c| c.parse::<u64>().ok())) {
        (Some(cand), Some(cur)) => cand < cur,
        _ => false,
    }
}

/// 1.2.1: Kontext-Decken-Advisory — höchste bestandene Sprosse
/// (Needle+Logik ok, gemessener Decode > 0) aus den geswepten
/// --max-context-Schritten vs. aktuelles Fenster. Eingang:
/// (wert, needle_pass, logic_pass, decode).
pub fn context_ceiling_advisory(rungs: &[(u64, bool, bool, f64)], current: Option<u64>) -> Option<String> {
    let passed: Vec<(u64, bool, bool, f64)> = rungs.iter().copied().filter(|r| r.1 && r.2 && r.3 > 0.0).collect();
    if passed.is_empty() { return None; }
    let best = passed.iter().max_by_key(|r| r.0).unwrap();
    let (best_val, best_d) = (best.0, best.3);
    let mut s = format!("Kontext-Decke (ausgelotet): höchste bestandene Sprosse = {best_val} Tokens ({best_d:.1} tok/s, Needle+Logik ok).\n");
    match current {
        Some(cur) if cur < best_val => s.push_str(&format!("Vorschlag: aktuelles Fenster ({cur}) liegt unter der ausgeloteten Decke — erweiterbar: --require --max-context={best_val} (Entscheidung beim Nutzer).\n")),
        Some(cur) => s.push_str(&format!("Aktuelles Fenster ({cur}) liegt bei oder über der ausgeloteten Decke — kein Handlungsbedarf.\n")),
        None => s.push_str(&format!("Vorschlag: --max-context ist im Profil nicht gesetzt — höchste bestandene Sprosse {best_val} kann explizit gesetzt werden (--require --max-context={best_val}).\n")),
    }
    Some(s)
}

pub fn tune_strata(
    profile_path: &str,
    host: &str,
    port: u16,
    model: &str,
    candidates: &HashMap<String, Vec<String>>,
    // F4: Feste Pins (`FLAG=*** — werden nie geswept, in Baseline und
    // jedem Trial erzwungen und im finalen Profil gesetzt.
    pins: &HashMap<String, String>,
    // Wort-Budget für den validen Stress-Needle-Benchmark (großes Kontextfenster).
    stress_tokens: usize,
    max_output: usize,
    max_passes: usize,
    apply: bool,
    // 1.2.1 (Björn 09.12.): KV-Trade-off = Nutzerentscheidung. Mit Flag:
    // Sub-int8-Kandidaten (k8v4/q4_0) werden übernommen, wenn Gates passen
    // und echter Decode-Gewinn da ist. Ohne Flag: nur Vorschlag.
    allow_kv_tradeoff: bool,
    policy: &RestartPolicy,
    log_path: Option<&str>,
) -> Result<TuneResult, String> {
    // Freigabe-Gate VOR jeglichen Side Effects (kein Bak, kein Snapshot, kein Restart).
    if !policy.allows("strata.service") {
        return Err(policy.denial("strata.service"));
    }
    // F4: Pins validieren, bevor irgendetwas geschrieben wird — unbekanntes
    // Flag bricht ab, statt einen Teillauf mit kaputten Pins zu fahren.
    let (engine_pins, launcher_pins) = prepare_pins(pins)?;
    let original = std::fs::read_to_string(profile_path).unwrap_or_default();
    let bak_path = format!("{}.agentguard-bak", profile_path);
    // Always back up the original profile so rollback is possible later.
    std::fs::write(&bak_path, &original).ok();
    // Transaktions-Snapshot für verify/rollback + Audit-Log (S3).
    let snap_dir = format!("{}.agentguard-tx", profile_path);
    let mut tx = transaction::snapshot(profile_path, &snap_dir)
        .map_err(|e| format!("cannot snapshot strata profile: {e}"))?;
    // B1: Sofort beim Start loggen — ein abgestürzter Lauf lässt die Transaktion
    // im Audit-Log zurück (Status "snapshot", Doctor zieht sie nach).
    if let Some(lp) = log_path {
        if let Err(e) = transaction::update_log(&tx, lp) {
            eprintln!("tune audit log not writable: {e}");
        }
    }

    let parse_args = |json: &str| -> Vec<String> {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(json) {
            if let Some(a) = v["args"].as_array() {
                return a.iter().map(|x| x.as_str().unwrap_or("").to_string()).collect();
            }
        }
        Vec::new()
    };
    let write_args = |args: &Vec<String>| {
        let mut root: serde_json::Value = serde_json::from_str(&original).unwrap_or(serde_json::json!({}));
        // F4: Launcher-Pins sind einfache Top-Level-Keys im Profil.
        for (k, v) in &launcher_pins {
            root[k.clone()] = serde_json::Value::from(v.clone());
        }
        // Fix1 (09.12.): Spec-Sync — Control-Layer überschreibt `--spec` aus
        // den args mit `qwen4_mtp_spec`; expliziter Pin für den Key gewinnt.
        if !launcher_pins.contains_key(MTP_SPEC_CONFIG_KEY) {
            sync_spec_field(&mut root, args);
        }
        root["args"] = serde_json::Value::from(args.clone());
        std::fs::write(profile_path, serde_json::to_string(&root).unwrap()).ok();
    };
    let restarts = std::cell::Cell::new(0u32);
    let restart_service = || {
        restarts.set(restarts.get() + 1);
        if let Err(e) = restart_strata_service() {
            eprintln!("strata restart failed: {e}");
        }
    };
    let wait_ready = || -> bool {
        // 300 s: ein 35B-Modell kann Minuten zum Laden brauchen.
        for _ in 0..300 {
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
    // Valider Stress-Test (2026-12-08): großes, variationsreiches Kontext-
    // fenster + vergrabene geheime Nummer + Arithmetik — in EINER Streaming-
    // Completion. Liefert reale Decode-Geschwindigkeit unter KV-Last plus
    // Needle- und Logic-Treffer aus derselben Antwort. Kein degenerierter
    // 1000x-"word"-Prompt (Spec-Burst-Artefakt), keine separaten API-Calls.
    // A (09.12.): gibt auch prefill_tps + ttft_ms durch — Grundlage der
    // prefill-bewussten Entscheidungsregel.
    let bench_n = |n: usize| -> Vec<(f64, f64, f64, bool, bool)> {
        let target = BenchmarkTarget { provider: "strata".into(), host: host.into(), port, path: "/v1/chat/completions".into(), model: model.into() };
        let mut out = Vec::new();
        for _ in 0..n {
            match run_stress_benchmark(&target, stress_tokens, max_output, 240_000) {
                Ok(r) => out.push((r.decode_tps, r.prefill_tps, r.ttft_ms, r.needle_hit, r.logic_hit)),
                Err(_) => out.push((0.0, 0.0, 0.0, false, false)),
            }
        }
        out
    };
    // F-B (09.12.): EIN Restart + MEASURE_REPEATS Läufe auf derselben Instanz
    // → Median + Qualitäts-Mehrheit. Vorher: je Messung ein Restart und eine
    // kalte Einmalmessung (Warm-up-Bias + Rauschen = Fake-Gewinne).
    let measure = |args: &Vec<String>| -> (f64, f64, f64, bool, bool) {
        if !apply_and_restart(args) { return (0.0, 0.0, 0.0, false, false); }
        let runs = bench_n(MEASURE_REPEATS);
        let ds: Vec<f64> = runs.iter().map(|r| r.0).collect();
        let pfs: Vec<f64> = runs.iter().map(|r| r.1).collect();
        let tts: Vec<f64> = runs.iter().map(|r| r.2).collect();
        let ns: Vec<bool> = runs.iter().map(|r| r.3).collect();
        let ls: Vec<bool> = runs.iter().map(|r| r.4).collect();
        let (needle, logic) = quality_majority(&ns, &ls);
        (median_of(&ds), median_of(&pfs), median_of(&tts), needle, logic)
    };

    let mut base_args = parse_args(&original);
    // F4: Pins sind Teil der Baseline — der Nutzer will sie unabhängig vom Sweep.
    for (flag, value) in &engine_pins {
        set_arg(&mut base_args, flag, value);
    }
    // B3-Robustheit + F-B (09.12.): Baseline nutzt dasselbe Protokoll wie die
    // Trials — EIN Restart, MEASURE_REPEATS Läufe, Median. (Vorher: Mittel
    // aus zwei kalten Einmalmessungen mit je eigenem Restart.)
    let (base_decode, base_prefill, base_ttft, _, _) = measure(&base_args);
    let mut current = base_args.clone();
    let mut best_decode = base_decode;
    let mut best_prefill = base_prefill;
    let mut steps = Vec::new();
    // F1: Koordinaten-Abstieg — jeder Parameter wird einzeln gegen den aktuellen
    // Bestwert gemessen (Pro-Pass-Reset), nie kumulativ aufeinandergestapelt.
    // Der Scan-Modus ändert nur die Kandidatenbreite, nie die Isolation.
    if apply && max_passes < 2 {
        eprintln!("WARNUNG: --passes 1 misst jeden Parameter nur einmal gegen die Baseline. Ein zweiter Pass findet Kombinationen, die einzeln unsichtbar bleiben (--passes 2 empfohlen).");
    }
    let meanings: HashMap<String, String> = crate::params::params_for("strata")
        .iter().map(|p| (p.flag.to_string(), p.meaning.to_string())).collect();
    for _pass in 0..max_passes {
        let mut improved_this_pass = false;
        for (param, values) in candidates {
            // F4: Gepinnte Parameter werden nicht geswept — ihr Wert steht fest.
            if pins.contains_key(param) { continue; }
            let cur_kv = if param == "--kv" { arg_value(&current, "--kv") } else { None };
            // 1.2.1: aktuelles Kontextfenster als Guard-Referenz (Downgrade-Schutz).
            let cur_ctx = if param == "--max-context" { arg_value(&current, "--max-context") } else { None };
            for v in values {
                let mut trial = current.clone();
                set_arg(&mut trial, param, v);
                // F4: Pins gewinnen gegen jeden Trial-Wert.
                for (flag, value) in &engine_pins {
                    set_arg(&mut trial, flag, value);
                }
                if trial == current { continue; }
                // F-B (09.12.): EIN Restart + MEASURE_REPEATS Läufe → Median +
                // Qualitäts-Mehrheit (measure). Der alte B4-Retry (Re-Messung
                // mit eigenem Restart, Max-Wert-Übernahme) verstärkte den
                // Warm-up-Bias: Retry-Läufe sind systematisch wärmer als der
                // Erstlauf derselben Instanz.
                let (d, pf, ttft, needle, logic) = measure(&trial);
                // A (09.12.) + F-B: improved = Decode-Gewinn über Noise-Floor
                // (> 5 %) ODER (Decode neutral UND Prefill-Gewinn ≥ 10 %) —
                // und Qualitäts-Mehrheit. Prefill-Ergebnisse fließen in
                // Entscheidung + Why ein.
                let mut improved = needle && logic && prefill_aware_improved(d, best_decode, pf, best_prefill);
                let prefill_info: PrefillInfo = if pf > 0.0 { Some((pf, best_prefill, ttft)) } else { None };
                let mut why = build_why(&meanings, param, v, best_decode, d, needle, logic, improved, prefill_info);
                // 1.2.1 (Björn 09.12., lockert die Regel vom 08.12.): KV-
                // Trade-off = Nutzerentscheidung. Mit --allow-kv-tradeoff:
                // Übernahme bei Gates + echtem Gewinn, ohne Flag: Vorschlag
                // mit konkreten Zahlen (Spielraum für 256k–512k Kontext).
                if param == "--kv" && kv_sub_int8_downgrade(v, cur_kv.as_deref()) && (d > best_decode || improved) {
                    let (adopt, w) = kv_tradeoff_decision(v, allow_kv_tradeoff, needle, logic, d, best_decode);
                    improved = adopt;
                    why = w;
                }
                // 1.2.1: Kontext-Downgrade-Guard — Sprossen unter dem aktuellen
                // Fenster werden gemessen (Decken-Daten), aber nie automatisch
                // übernommen: kleineres Fenster = Trunkierungs-Risiko.
                if param == "--max-context" && context_downgrade(v, cur_ctx.as_deref()) && improved {
                    improved = false;
                    why = format!(
                        "Gemessen: --max-context {} = {:.1} tok/s (Baseline {:.1}, Needle {}, Logik {}) — kleiner als das aktuelle Fenster ({}): Trunkierungs-Risiko für echte Arbeitsläufe. Nicht angewendet (Kontext-Guard 1.2.1). Als Option vorgemerkt; explizite Übernahme: --require --max-context={}.",
                        v, d, best_decode,
                        if needle { "ok" } else { "FAIL" }, if logic { "ok" } else { "FAIL" },
                        cur_ctx.as_deref().unwrap_or("?"), v
                    );
                }
                steps.push(TuneStep { param: param.clone(), from: String::new(), to: v.clone(), baseline_decode: best_decode, measured_decode: d, improved, needle_pass: needle, logic_pass: logic, why, measured_prefill: pf, ttft_ms: ttft });
                if improved { best_decode = d; if pf > 0.0 { best_prefill = pf; } current = trial; improved_this_pass = true; }
            }
        }
        if !improved_this_pass { break; }
    }

    // Apply or rollback (S3: Transaktions-Verify + Audit-Log)
    let applied = apply && best_decode > base_decode;
    // F-A (09.12.): Post-Apply-Re-Messung — verify bekam bisher best_decode
    // (Trial-BESTWERT) "blind"; das applied Profil wurde nie selbst gemessen.
    let mut post_apply_decode: Option<f64> = None;
    let mut post_apply_prefill: Option<f64> = None;
    if applied {
        write_args(&current);
        // B2: after_hash = das tatsächlich geschriebene Profil (vorher blieb
        // before_hash stehen -> Audit-Log zeigte before==after, der
        // Rollback-Check war blind).
        tx.after_hash = transaction::hash_file(profile_path)?;
        restart_service();
        // Verify the applied config is live
        thread::sleep(Duration::from_secs(3));
        let _ = wait_ready();
        // F-A (09.12.): MEASURE_REPEATS Läufe auf der applied-Instanz (KEIN
        // weiterer Restart), Median geht an verify_and_rollback; Regression
        // über 0.2-Toleranz → Snapshot-Restore + zweiter Restart lädt ihn.
        let post_runs = bench_n(MEASURE_REPEATS);
        let post_d: Vec<f64> = post_runs.iter().map(|r| r.0).collect();
        let post_pf: Vec<f64> = post_runs.iter().map(|r| r.1).collect();
        let post_decode = median_of(&post_d);
        post_apply_decode = Some(post_decode);
        post_apply_prefill = Some(median_of(&post_pf));
        transaction::verify_and_rollback(&mut tx, base_decode, post_decode, 0.2)?;
    } else {
        // Restore original profile and restart
        std::fs::write(profile_path, &original).ok();
        tx.after_hash = transaction::hash_file(profile_path).unwrap_or_else(|_| tx.before_hash.clone());
        restart_service();
        let _ = wait_ready();
        tx.before_metric = Some(base_decode);
        tx.after_metric = Some(best_decode);
        tx.status = "not_applied".into();
    }
    let mut bp = HashMap::new();
    let mut i = 0;
    while i < current.len() {
        if current[i].starts_with('-') {
            // Bare-Bool-Flag (nächstes Token ist Flag oder Ende): Wert "true",
            // nur 1 Schritt weiter — sonst würde das nächste Flag übersprungen
            // (Extraktions-Bug bei --no-ple & Co.).
            let next_is_flag = current.get(i + 1).map(|n| n.starts_with('-')).unwrap_or(false);
            let val = if next_is_flag {
                "true".to_string()
            } else {
                current.get(i + 1).cloned().unwrap_or_else(|| "true".to_string())
            };
            bp.insert(current[i].clone(), val);
            i += if next_is_flag { 1 } else { 2 };
        } else { i += 1; }
    }
    // F4: Pins sind immer Teil der Best-Parameter (sie wurden nie angefasst).
    for (flag, value) in &engine_pins {
        bp.insert(flag.clone(), value.clone());
    }
    for (k, v) in &launcher_pins {
        bp.insert(format!("--{k}"), v.clone());
    }
    tx.engine = Some("strata".into());
    tx.note = Some(serde_json::json!({
        "best_params": bp.clone(),
        "baseline_decode": base_decode,
        "best_decode": best_decode,
        "baseline_prefill": base_prefill,
        "best_prefill": best_prefill,
        "post_apply_decode": post_apply_decode,
        "post_apply_prefill": post_apply_prefill,
        "baseline_ttft_ms": base_ttft,
        "restarts": restarts.get(),
        "apply": apply,
        "steps": steps.len(),
        "pins": pins,
    }).to_string());
    let mut summary_card = build_summary_card(base_decode, best_decode, &steps, applied, restarts.get(), pins);
    // A (09.12.): Prefill-Ergebnis mit auf die Zusammenfassungskarte.
    if base_prefill > 0.0 {
        summary_card.push_str(&format!("Prefill: Baseline {:.0} tok/s (TTFT {:.0} ms) -> Lauf-Bestwert {:.0} tok/s.\n", base_prefill, base_ttft, best_prefill));
    }
    // F-A (09.12.): Post-Apply-Re-Messung auf der Zusammenfassungskarte.
    if let Some(pd) = post_apply_decode.filter(|v| *v > 0.0) {
        let pfs = post_apply_prefill.unwrap_or(0.0);
        let pf_part = if pfs > 0.0 { format!(", Prefill {:.0} tok/s", pfs) } else { String::new() };
        summary_card.push_str(&format!("Post-Apply-Check ({} Läufe, Median): {:.1} tok/s Decode{}\n", MEASURE_REPEATS, pd, pf_part));
    }
    // 1.2.1: Kontext-Decken-Advisory aus den geswepten --max-context-Schritten
    // (höchste bestandene Sprosse vs. aktuelles Fenster — „das Maximum ausloten").
    let ctx_rungs: Vec<(u64, bool, bool, f64)> = steps.iter()
        .filter(|st| st.param == "--max-context")
        .filter_map(|st| st.to.parse::<u64>().ok().map(|v| (v, st.needle_pass, st.logic_pass, st.measured_decode)))
        .collect();
    if !ctx_rungs.is_empty() {
        let cur_ctx_bp = bp.get("--max-context").and_then(|v| v.parse::<u64>().ok());
        if let Some(adv) = context_ceiling_advisory(&ctx_rungs, cur_ctx_bp) {
            summary_card.push_str(&adv);
        }
    }
    if let Some(lp) = log_path {
        // B1: Eintrag aktualisieren (id ist beim Start schon geloggt) — keine Duplikate.
        if let Err(e) = transaction::update_log(&tx, lp) {
            eprintln!("tune audit log not writable: {e}");
        }
    }
    Ok(TuneResult { engine: "strata".into(), baseline_decode: base_decode, baseline_ttft: base_ttft, baseline_prefill: base_prefill, steps, best_params: bp, applied, restarts: restarts.get(), summary_card })
}

/// Roll back a previously applied Strata tune: restore the `.agentguard-bak`
/// profile and restart the service. Wie jeder Service-Restart braucht auch der
/// Rollback die explizite Freigabe (`RestartPolicy`).
pub fn rollback_strata(profile_path: &str, host: &str, port: u16, policy: &RestartPolicy) -> Result<bool, String> {
    if !policy.allows("strata.service") {
        return Err(policy.denial("strata.service"));
    }
    let bak_path = format!("{}.agentguard-bak", profile_path);
    let original = match std::fs::read_to_string(&bak_path) {
        Ok(s) => s,
        Err(_) => return Ok(false),
    };
    std::fs::write(profile_path, &original).ok();
    restart_strata_service()?;
    // 300 s: ein 35B-Modell kann Minuten zum Laden brauchen.
    for _ in 0..300 {
        if let Ok(r) = crate::http::http_get(host, port, "/v1/models", 3000) {
            if r.status == 200 { return Ok(true); }
        }
        thread::sleep(Duration::from_millis(1000));
    }
    Ok(false)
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

/// Synthetischer Audit-Eintrag für Engines, die nur zur Laufzeit messen und keine
/// Config-Datei schreiben (llama.cpp/Ollama): landet mit Status "measured"
/// bzw. "measured_improved" im gleichen Transaktions-Log (S3), `applied: false`
/// steht in der Notiz. IDs sind stabil über Zeit + PID + Engine.
fn record_runtime_run(
    log_path: Option<&str>,
    engine: &str,
    target: &str,
    base_params: &HashMap<String, String>,
    best_params: &HashMap<String, String>,
    baseline_decode: f64,
    best_decode: f64,
    steps: usize,
) {
    let Some(lp) = log_path else { return };
    let sorted = |m: &HashMap<String, String>| -> std::collections::BTreeMap<String, String> {
        m.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    };
    let base_json = serde_json::to_string(&sorted(base_params)).unwrap_or_default();
    let best_json = serde_json::to_string(&sorted(best_params)).unwrap_or_default();
    let improved = best_decode > baseline_decode;
    let epoch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let tx = Transaction {
        id: format!("tx-{epoch}-{engine}-{}", std::process::id()),
        config_path: target.to_string(),
        snapshot_path: String::new(),
        before_hash: transaction::hash_str(&base_json),
        after_hash: transaction::hash_str(&best_json),
        before_metric: Some(baseline_decode),
        after_metric: Some(best_decode),
        status: if improved { "measured_improved" } else { "measured" }.into(),
        rolled_back: false,
        created_at_epoch: epoch,
        engine: Some(engine.to_string()),
        note: Some(serde_json::json!({
            "applied": false,
            "base_params": base_params,
            "best_params": best_params,
            "steps": steps,
        }).to_string()),
    };
    if let Err(e) = transaction::append_log(&tx, lp) {
        eprintln!("tune audit log not writable: {e}");
    }
}

/// Run the closed-loop tuning for a llama.cpp instance we control.
/// `base_params` is the fixed basis; `candidates` lists params to try with values.
/// `log_path` schreibt einen synthetischen Audit-Eintrag ins Transaktions-Log (S3).
pub fn tune_llama(
    model: &str,
    port: u16,
    base_params: &HashMap<String, String>,
    candidates: &HashMap<String, Vec<String>>,
    prompt_tokens: usize,
    max_output: usize,
    gpu: &str,
    max_passes: usize,
    log_path: Option<&str>,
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
                let (d, t, needle, logic) = measure(&trial);
                let improved = needle && logic && d > best_decode;
                steps.push(TuneStep {
                    param: param.clone(),
                    from: current.get(param).cloned().unwrap_or_default(),
                    to: v.clone(),
                    baseline_decode: best_decode,
                    measured_decode: d,
                    improved,
                    needle_pass: needle,
                    logic_pass: logic,
                    why: String::new(),
                    measured_prefill: 0.0,
                    ttft_ms: t,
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

    record_runtime_run(log_path, "llama.cpp", "llama.cpp:runtime-args", base_params, &current, base_decode, best_decode, steps.len());
    TuneResult {
        engine: "llama".into(),
        baseline_decode: base_decode,
        baseline_ttft: base_ttft,
        baseline_prefill: 0.0,
        steps,
        best_params: current,
        applied: false,
        restarts: 0,
        summary_card: String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::{Read, Write};

    #[test]
    fn kv_sub_int8_downgrade_classification() {
        // Sub-int8-Kandidaten von int8 aus = Trade-off-Klassifizierung
        assert!(kv_sub_int8_downgrade("q4_0", Some("int8")));
        assert!(kv_sub_int8_downgrade("k8v4", Some("int8")));
        assert!(kv_sub_int8_downgrade("q4_0", None)); // ohne --kv im Profil: Default int8-annahme
        // Upgrades/Präzisionserhöhungen bleiben normal
        assert!(!kv_sub_int8_downgrade("int8", Some("fp16")));
        assert!(!kv_sub_int8_downgrade("fp16", Some("int8")));
        assert!(!kv_sub_int8_downgrade("int8", Some("q4_0")));
        assert!(!kv_sub_int8_downgrade("k8v4", Some("q4_0")));
        assert!(!kv_sub_int8_downgrade("fp16", Some("fp16")));
    }

    /// 1.2.1: KV-Trade-off = Nutzerentscheidung. Flag+Gates+Gewinn →
    /// Übernahme, sonst nur Vorschlag.
    #[test]
    fn kv_tradeoff_decision_user_choice() {
        // Mit Flag + Needle/Logik ok + echter Gewinn (> 5 %) → übernommen.
        let (adopt, why) = kv_tradeoff_decision("k8v4", true, true, true, 170.0, 160.0);
        assert!(adopt, "allow+gates+gain muss übernehmen");
        assert!(why.contains("--allow-kv-tradeoff"));
        // Ohne Flag → nur Vorschlag.
        let (adopt, why) = kv_tradeoff_decision("k8v4", false, true, true, 170.0, 160.0);
        assert!(!adopt);
        assert!(why.contains("Vorschlag") && why.contains("--require"));
        // Mit Flag, aber Needle FAIL → keine Übernahme.
        let (adopt, _) = kv_tradeoff_decision("q4_0", true, false, true, 170.0, 160.0);
        assert!(!adopt, "Needle-Fail blockiert Auto-Übernahme");
        // Mit Flag, aber Gewinn unter Noise-Floor (160×1.05 = 168) → Vorschlag.
        let (adopt, _) = kv_tradeoff_decision("q4_0", true, true, true, 167.0, 160.0);
        assert!(!adopt, "Gewinn ≤ 5 % ist kein echter Gewinn");
        let (adopt, _) = kv_tradeoff_decision("k8v4", true, true, true, 168.1, 160.0);
        assert!(adopt, "Gewinn > 5 % übernimmt");
    }

    /// 1.2.1: Kontext-Guard — nur Sprossen UNTER dem aktuellen Fenster blockiert.
    #[test]
    fn context_downgrade_guard_blocks_smaller_only() {
        assert!(context_downgrade("32768", Some("131072")));
        assert!(!context_downgrade("262144", Some("131072")));
        assert!(!context_downgrade("131072", Some("131072")), "gleiches Fenster ist kein Downgrade");
        assert!(!context_downgrade("abc", Some("131072")), "unparsbar → kein Guard");
        assert!(!context_downgrade("32768", None), "kein aktueller Wert → kein Guard");
    }

    /// 1.2.1: Decken-Advisory — höchste bestandene Sprosse, Erweiterungs-
    /// Vorschlag wenn aktuell darunter.
    #[test]
    fn context_ceiling_advisory_suggests_expansion() {
        let rungs = vec![
            (8192u64, false, false, 0.0),
            (131072, true, true, 150.0),
            (262144, true, true, 140.0),
            (524288, false, true, 0.0),
        ];
        let adv = context_ceiling_advisory(&rungs, Some(131072)).unwrap();
        assert!(adv.contains("262144"), "höchste bestandene Sprosse ist die Decke");
        assert!(adv.contains("erweiterbar"), "Erweiterungs-Vorschlag wenn aktuell < Decke");
        let adv2 = context_ceiling_advisory(&rungs, Some(262144)).unwrap();
        assert!(adv2.contains("kein Handlungsbedarf"));
        let adv3 = context_ceiling_advisory(&rungs, None).unwrap();
        assert!(adv3.contains("nicht gesetzt"));
        assert!(context_ceiling_advisory(&[(8192, false, false, 0.0)], None).is_none(), "keine bestandene Sprosse → kein Advisory");
    }

    #[test]
    fn arg_value_reads_first_flag_value() {
        let args = vec!["--serve".to_string(), "--kv".to_string(), "q4_0".to_string(), "--spec".to_string(), "2".to_string()];
        assert_eq!(arg_value(&args, "--kv").as_deref(), Some("q4_0"));
        assert_eq!(arg_value(&args, "--spec").as_deref(), Some("2"));
        assert_eq!(arg_value(&args, "--kv-resident"), None);
    }

    #[test]
    fn restart_policy_suffix_insensitive() {
        let p = RestartPolicy::new(&["strata".to_string()]);
        assert!(p.allows("strata.service"));
        assert!(p.allows("strata"));
        assert!(!p.allows("llama-vision.service"));
        let empty = RestartPolicy::default();
        assert!(!empty.allows("strata.service"));
        assert!(empty.denial("strata.service").contains("strata.service"));
    }

    #[test]
    fn tune_strata_denied_without_approval_touches_nothing() {
        let dir = format!("{}/ag-tune-denied-{}", std::env::temp_dir().display(), std::process::id());
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let profile = format!("{dir}/profile.json");
        let content = "{\"args\":[\"--spec\",\"4\"]}";
        fs::write(&profile, content).unwrap();
        let policy = RestartPolicy::default();
        let r = tune_strata(&profile, "127.0.0.1", 8280, "m", &HashMap::new(), &HashMap::new(), 100, 50, 1, false, false, &policy, None);
        let err = r.err().unwrap_or_default();
        assert!(err.contains("nicht freigegeben"), "unexpected: {err}");
        // Keine Side-Effects: kein Bak, kein Snapshot-Verzeichnis, Profil unverändert
        assert!(!std::path::Path::new(&format!("{profile}.agentguard-bak")).exists());
        assert!(!std::path::Path::new(&format!("{profile}.agentguard-tx")).exists());
        assert_eq!(fs::read_to_string(&profile).unwrap(), content);
        let _ = fs::remove_dir_all(&dir);
    }

    /// F4: Ein unbekannter Pin bricht ab, BEVOR irgendetwas geschrieben wird.
    #[test]
    fn tune_strata_invalid_pin_aborts_before_side_effects() {
        let dir = format!("{}/ag-tune-pin-{}", std::env::temp_dir().display(), std::process::id());
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let profile = format!("{dir}/profile.json");
        let content = "{\"args\":[\"--spec\",\"4\"]}";
        fs::write(&profile, content).unwrap();
        let policy = RestartPolicy::new(&["strata".to_string()]);
        let mut pins = HashMap::new();
        pins.insert("--gibts-nicht".to_string(), "1".to_string());
        let r = tune_strata(&profile, "127.0.0.1", 8280, "m", &HashMap::new(), &pins, 100, 50, 1, false, false, &policy, None);
        let err = r.err().unwrap_or_default();
        assert!(err.contains("kein bekanntes Strata-Flag"), "unexpected: {err}");
        assert!(!std::path::Path::new(&format!("{profile}.agentguard-bak")).exists());
        assert!(!std::path::Path::new(&format!("{profile}.agentguard-tx")).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn set_arg_bare_bool_and_value_handling() {
        let mut args: Vec<String> = vec!["--kv".into(), "int8".into(), "--no-ple".into()];
        set_arg(&mut args, "--kv", "q4_0");
        assert_eq!(args, vec!["--kv", "q4_0", "--no-ple"]);
        // Bare-Bool "true": ist es schon, bleibt es (kein doppeltes Flag).
        set_arg(&mut args, "--no-ple", "true");
        assert_eq!(args, vec!["--kv", "q4_0", "--no-ple"]);
        // Neues Flag + Wert.
        set_arg(&mut args, "--spec", "4");
        assert_eq!(args, vec!["--kv", "q4_0", "--no-ple", "--spec", "4"]);
        // "false" entfernt das Bare-Flag, frisst das nächste Flag nicht.
        set_arg(&mut args, "--no-ple", "false");
        assert_eq!(args, vec!["--kv", "q4_0", "--spec", "4"]);
        // Bare-Bool "true" bei Abwesenheit: wird angehängt.
        set_arg(&mut args, "--kv-grow", "true");
        assert_eq!(args.last().unwrap(), "--kv-grow");
        // Wert überschreibt nie ein benachbartes Flag, sondern wird eingefügt.
        let mut a2: Vec<String> = vec!["--a".into(), "--b".into()];
        set_arg(&mut a2, "--a", "2");
        assert_eq!(a2, vec!["--a", "2", "--b"]);
        // Alt-Schreibweise flag+value bei bool: verwaister Wert geht mit runter.
        let mut a3: Vec<String> = vec!["--x".into(), "false".into(), "--y".into()];
        set_arg(&mut a3, "--x", "false");
        assert_eq!(a3, vec!["--y"]);
    }

    #[test]
    fn prepare_pins_splits_engine_and_launcher() {
        let mut pins = HashMap::new();
        pins.insert("--kv".to_string(), "int8".to_string());
        pins.insert("--effort".to_string(), "high".to_string());
        let (engine, launcher) = prepare_pins(&pins).unwrap();
        assert_eq!(engine, vec![("--kv".to_string(), "int8".to_string())]);
        assert_eq!(launcher.get("effort").map(|s| s.as_str()), Some("high"));
    }

    #[test]
    fn prepare_pins_rejects_unknown_and_vision() {
        let mut pins = HashMap::new();
        pins.insert("--quatsch".to_string(), "1".to_string());
        let e = prepare_pins(&pins).err().unwrap_or_default();
        assert!(e.contains("kein bekanntes Strata-Flag"), "{e}");
        let mut pins2 = HashMap::new();
        pins2.insert("--vision".to_string(), "true".to_string());
        let e2 = prepare_pins(&pins2).err().unwrap_or_default();
        assert!(e2.contains("mmproj"), "{e2}");
        let mut pins3 = HashMap::new();
        pins3.insert("kv".to_string(), "int8".to_string());
        let e3 = prepare_pins(&pins3).err().unwrap_or_default();
        assert!(e3.contains("--flag=wert"), "{e3}");
    }

    /// F3: build_why erklärt Übernahme, Verworfen (langsam) und Verworfen
    /// (Qualität) in Menschen Deutsch.
    #[test]
    fn build_why_explains_adoption_and_rejection() {
        let mut meanings = HashMap::new();
        meanings.insert("--kv".to_string(), "KV-Cache-Quantisierung".to_string());
        let w = build_why(&meanings, "--kv", "q4_0", 66.0, 80.0, true, true, true, None);
        assert!(w.contains("Übernommen"), "{w}");
        assert!(w.contains("KV-Cache-Quantisierung"), "{w}");
        let w2 = build_why(&meanings, "--kv", "fp16", 66.0, 50.0, true, true, false, None);
        assert!(w2.contains("Verworfen"), "{w2}");
        let w3 = build_why(&meanings, "--kv", "q8_0", 66.0, 80.0, false, true, false, None);
        assert!(w3.contains("Needle-Test"), "{w3}");
        let w4 = build_why(&meanings, "--kv", "q8_0", 66.0, 0.0, false, false, false, None);
        assert!(w4.contains("AUSFALL"), "{w4}");
    }

    /// A (09.12.) + F-B: Entscheidungsregel — Decode-Gewinn über Noise-Floor
    /// (> 5 %) gewinnt; Prefill gewinnt nur, wenn Decode nahezu neutral
    /// (≥ 98 %) UND Prefill ≥ 10 % schneller ist. Messausfall (0) deaktiviert
    /// die Prefill-Regel.
    #[test]
    fn prefill_aware_decision_rule() {
        // Decode-Gewinn > 5 % → improved, auch wenn der Prefill einbricht.
        assert!(prefill_aware_improved(150.0, 140.0, 1000.0, 2000.0));
        // Decode neutral (-1 %) + Prefill +15 % → improved.
        assert!(prefill_aware_improved(138.6, 140.0, 2300.0, 2000.0));
        // Decode exakt gleich + klarer Prefill-Gewinn → improved.
        assert!(prefill_aware_improved(140.0, 140.0, 2500.0, 2000.0));
        // Decode-Verlust > 2 % → nein, selbst mit Prefill-Gewinn.
        assert!(!prefill_aware_improved(130.0, 140.0, 2300.0, 2000.0));
        // Decode neutral, aber Prefill <+10 % → nein.
        assert!(!prefill_aware_improved(139.0, 140.0, 2100.0, 2000.0));
        // Prefill nicht gemessen (0) → nur Decode entscheidet.
        assert!(!prefill_aware_improved(139.0, 140.0, 0.0, 2000.0));
        // +5.7 % über Noise-Floor → ja (alte Regel: 141 > 140 hätte gereicht).
        assert!(prefill_aware_improved(148.0, 140.0, 0.0, 0.0));
        // Prefill-Bestwert unbekannt → Prefill-only-Übernahme gesperrt.
        assert!(!prefill_aware_improved(140.0, 140.0, 2500.0, 0.0));
    }

    /// F-B (09.12.): Noise-Floor — Übernahme erst JENSEITS von +5 %; am
    /// exakten Schwellwert (140 × 1.05 = 147) greift sie nicht.
    #[test]
    fn adoption_threshold_noise_floor() {
        assert!(!prefill_aware_improved(147.0, 140.0, 0.0, 0.0)); // exakt +5 % → nein
        assert!(prefill_aware_improved(147.1, 140.0, 0.0, 0.0));   // über +5 % → ja
        assert!(!prefill_aware_improved(141.0, 140.0, 0.0, 0.0));  // +0.7 % Rauschen → nein
        assert!(prefill_aware_improved_gain(143.0, 140.0, 0.0, 0.0, 0.0));  // min_gain 0 → ja
        assert!(!prefill_aware_improved_gain(143.0, 140.0, 0.0, 0.0, 0.05));
    }

    /// F-B (09.12.): Median verwirft Messausfälle (0.0) — Warm-up-Runs fallen
    /// nicht raus (die sind gültige Messungen), aber Ausreißer nach unten
    /// kippen den Median nicht mehr.
    #[test]
    fn median_of_ignores_failures() {
        assert_eq!(median_of(&[120.0, 160.0, 165.0]), 160.0);
        assert_eq!(median_of(&[120.0, 0.0, 165.0]), 142.5);
        assert_eq!(median_of(&[0.0, 0.0, 0.0]), 0.0);
        assert_eq!(median_of(&[]), 0.0);
        assert_eq!(median_of(&[100.0, 110.0, 120.0, 130.0]), 115.0);
    }

    /// F-B (09.12.): Qualitäts-Mehrheit — 2 von 3 Läufen genügen; leere
    /// Eingaben bestehen nie (kein Trial ohne Messung).
    #[test]
    fn quality_majority_vote() {
        assert_eq!(quality_majority(&[true, false, true], &[true, true, false]), (true, true));
        assert_eq!(quality_majority(&[true, false, false], &[true, false, false]), (false, false));
        assert_eq!(quality_majority(&[], &[]), (false, false));
        assert_eq!(quality_majority(&[true], &[false]), (true, false));
    }

    /// Fix1 (09.12.): Spec-Sync schreibt `qwen4_mtp_spec` mit, sobald `--spec`
    /// in den args steht; ohne `--spec` bleibt das Feld unangetastet
    /// (Snapshot/Rollback-Pfad intakt); ungültige Werte crashen nicht.
    #[test]
    fn sync_spec_field_writes_config_key() {
        let mut root = serde_json::json!({"qwen4_mtp_spec": 3, "args": ["--spec", "3"]});
        let args: Vec<String> = ["--mtp", "/x/mtp-rt", "--spec", "6", "--prefill", "4096"].iter().map(|s| s.to_string()).collect();
        sync_spec_field(&mut root, &args);
        assert_eq!(root["qwen4_mtp_spec"], serde_json::json!(6));
        let args2: Vec<String> = ["--prefill", "4096"].iter().map(|s| s.to_string()).collect();
        sync_spec_field(&mut root, &args2);
        assert_eq!(root["qwen4_mtp_spec"], serde_json::json!(6));
        let args3: Vec<String> = ["--spec", "abc"].iter().map(|s| s.to_string()).collect();
        sync_spec_field(&mut root, &args3);
        assert_eq!(root["qwen4_mtp_spec"], serde_json::json!(6));
    }

    /// A (09.12.): Der Why-Text enthält die Prefill-Zeile; eine per Prefill
    /// verantwortete Übernahme wird als solche erklärt (Decode neutral).
    #[test]
    fn build_why_shows_prefill_context() {
        let mut meanings = HashMap::new();
        meanings.insert("--prefill".to_string(), "Prompt-Verarbeitungs-Chunks".to_string());
        let w = build_why(&meanings, "--prefill", "8192", 140.0, 139.0, true, true, true, Some((2300.0, 2000.0, 7000.0)));
        assert!(w.contains("PREFILL: 2300 tok/s"), "{w}");
        assert!(w.contains("Decode neutral"), "{w}");
        let w2 = build_why(&meanings, "--prefill", "2048", 140.0, 138.0, true, true, false, Some((1900.0, 2000.0, 8000.0)));
        assert!(w2.contains("Prefill 1900 vs. 2000 tok/s"), "{w2}");
        // Alte Pfade ohne Prefill-Kontext behalten den klassischen Text.
        let w3 = build_why(&meanings, "--kv", "q4_0", 66.0, 80.0, true, true, true, None);
        assert!(!w3.contains("PREFILL"), "{w3}");
    }

    /// A (09.12.): Result-Dateien vor der Prefill-Unterstützung bleiben
    /// parsebar (serde-Defaults) — keine erzwungene Migration alter JSONs.
    #[test]
    fn tunestep_json_backwards_compatible() {
        let json = r#"{"param":"--kv","from":"","to":"q4_0","baseline_decode":1.0,"measured_decode":2.0,"improved":false,"needle_pass":true,"logic_pass":true,"why":""}"#;
        let s: TuneStep = serde_json::from_str(json).unwrap();
        assert_eq!(s.measured_prefill, 0.0);
        assert_eq!(s.ttft_ms, 0.0);
    }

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

    #[test]
    fn parse_strata_argv_detects_serve_process() {
        let cmdline = "\0python3.12\0/home/f/.local/share/strata/components/control/0.1.74.4/strata.py\0serve\0--profile\0/home/f/.local/state/strata/launch/ud-iq4_xs-128k.json\0";
        let argv = parse_strata_argv(cmdline).expect("standalone serve must be detected");
        assert!(argv.contains(&"serve".to_string()));
        let pos = argv.iter().position(|a| a == "--profile").unwrap();
        assert!(argv[pos + 1].ends_with("ud-iq4_xs-128k.json"));
        // llama-server ist kein strata
        assert!(parse_strata_argv("\0llama-server\0-m\0model.gguf\0").is_none());
        // strata.py ohne serve (z. B. `strata.py status`) ist kein Server-Prozess
        assert!(parse_strata_argv("\0python3.12\0strata.py\0status\0").is_none());
    }

    #[test]
    fn profile_params_extracts_args() {
        let dir = format!("{}/ag-pp-{}", std::env::temp_dir().display(), std::process::id());
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let p = format!("{dir}/p.json");
        fs::write(&p, "{\"args\":[\"--spec\",\"3\",\"--kv\",\"int8\",\"--flash-attn\"]}").unwrap();
        let m = profile_params(&p);
        assert_eq!(m.get("--spec").map(|s| s.as_str()), Some("3"));
        assert_eq!(m.get("--kv").map(|s| s.as_str()), Some("int8"));
        assert_eq!(m.get("--flash-attn").map(|s| s.as_str()), Some("true"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn restart_env_override_short_circuits() {
        // AGENTGUARD_STRATA_RESTART_CMD gewinnt über systemctl/Standalone-Restart
        // — User/Agenten können ihren eigenen Restart-Kommando einspeisen.
        std::env::set_var("AGENTGUARD_STRATA_RESTART_CMD", "true");
        let r = restart_strata_service();
        std::env::remove_var("AGENTGUARD_STRATA_RESTART_CMD");
        assert!(r.is_ok(), "override must succeed: {r:?}");
        // Kaputtes Kommando -> Err, kein Panic
        std::env::set_var("AGENTGUARD_STRATA_RESTART_CMD", "exit 3");
        let r2 = restart_strata_service();
        std::env::remove_var("AGENTGUARD_STRATA_RESTART_CMD");
        assert!(r2.is_err());
    }
}
