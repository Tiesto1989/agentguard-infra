use clap::{Parser, Subcommand};

fn hex_bytes(s: &str) -> Vec<u8> {
    s.as_bytes().chunks(2).filter_map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect()
}

// Vendor public key (public by design; private key never ships to clients).
const TRUSTED_LICENSE_KEY: &str = "e43db3df630c99f71124df582199078ea1f10770c81ef3e1e1d0b6c5aa381c09";
/// Updater-Signatur-Schlüssel (VPS) — fest eingebettet, kein TOFU.
const DEFAULT_UPDATER_KEY: &str = "197f6b23e16c8532c6abc838facd5ea789be0c76b2920334039bfa8b3d368d61";

fn load_license(explicit: Option<&str>) -> Option<agentguard_core::license::SignedLicense> {
    let home = std::env::var("HOME").unwrap_or_default();
    let mut paths = Vec::new();
    if let Some(p) = explicit { paths.push(p.to_string()); }
    if let Ok(p) = std::env::var("AGENTGUARD_LICENSE") { paths.push(p); }
    paths.push("license.json".into());
    paths.push(format!("{home}/.agentguard/license.json"));
    for path in paths {
        let text = match std::fs::read_to_string(&path) { Ok(t) => t, Err(_) => continue };
        let signed: agentguard_core::license::SignedLicense = match serde_json::from_str(&text) { Ok(s) => s, Err(_) => continue };
        let hb = hex_bytes(TRUSTED_LICENSE_KEY);
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&hb);
        let vk = match ed25519_dalek::VerifyingKey::from_bytes(&arr) { Ok(k) => k, Err(_) => continue };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        if agentguard_core::license::validate(&signed, &vk, now).is_ok() { return Some(signed); }
    }
    None
}
use agentguard_core::{benchmark::{run_benchmark, run_benchmark_paused, run_baseline, BaselineConfig, BenchmarkTarget}, hardware, history, report};
use agentguard_providers::adapters::all_adapters;
use agentguard_providers::{ProviderAdapter, ProviderStatus};

#[derive(Parser)]
#[command(name = "agentguard", version, about = "AgentGuard — local-first AI infrastructure analysis (read-only scans)")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Hardware inventory (read-only) as JSON
    Scan,
    /// Provider discovery + health as JSON
    Providers,
    /// Run a benchmark against a local OpenAI-compatible endpoint
    Bench {
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value = "8280")]
        port: u16,
        #[arg(long, default_value = "local")]
        model: String,
        #[arg(long, default_value = "512")]
        prompt_tokens: usize,
        #[arg(long, default_value = "128")]
        max_output_tokens: usize,
        #[arg(long)]
        pause: bool,
        /// Valider Stress-Needle-Benchmark: großes Kontextfenster + vergrabene
        /// geheime Nummer + Arithmetik — realer Speed, Logic und Needle in einem Lauf.
        #[arg(long)]
        stress: bool,
        /// Stress-Kontextgröße (Wort-Budget, ~1,3 Tokens/Wort).
        #[arg(long = "context-tokens", default_value = "16384")]
        context_tokens: usize,
        #[arg(long, default_value = "agentguard.db")]
        db: String,
    },
    /// Clean hardware baseline: stop GPU services, run isolated llama-server, measure, restore
    Baseline {
        #[arg(long, default_value = "/home/fenris/.hermes/cache/scratch/qwen2.5-1.5b-q4k.gguf")]
        model: String,
        #[arg(long, default_value = "/usr/local/bin/llama-server")]
        llama_server: String,
        #[arg(long, default_value = "8282")]
        port: u16,
        #[arg(long, default_value = "0")]
        gpu: u32,
        #[arg(long, default_value = "4096")]
        ctx: usize,
        #[arg(long, default_value = "")]
        stop_services: String,
        #[arg(long, default_value = "1000")]
        prompt_tokens: usize,
        #[arg(long, default_value = "200")]
        max_output_tokens: usize,
        #[arg(long, default_value = "agentguard.db")]
        db: String,
    },
    /// Closed-loop tuning: fixed basis, stepwise param changes, measure, keep improvements
    Tune {
        #[arg(long, default_value = "")]
        model: String,
        #[arg(long, default_value = "8284")]
        port: u16,
        #[arg(long, default_value = "4096")]
        ctx: usize,
        #[arg(long, default_value = "99")]
        ngl: u32,
        #[arg(long, default_value = "1000")]
        prompt_tokens: usize,
        /// Wort-Budget für den validen Stress-Needle-Benchmark (Strata-Messung):
        /// großes Kontextfenster + vergrabene Nummer + Arithmetik in einem Lauf.
        #[arg(long = "stress-tokens", default_value = "16384")]
        stress_tokens: usize,
        #[arg(long, default_value = "200")]
        max_output: usize,
        #[arg(long, default_value = "1")]
        gpu: String,
        #[arg(long, default_value = "2")]
        passes: usize,
        #[arg(long, default_value = "llama")]
        engine: String,
        #[arg(long, default_value = "standard")]
        mode: String,
        #[arg(long, default_value = "false")]
        apply: bool,
        #[arg(long, default_value = "false")]
        rollback: bool,
        /// Dienste, deren Neustart in diesem Lauf erlaubt ist (mehrfach angebbar,
        /// z. B. --approve-restart strata). Ohne Freigabe wird strata.service
        /// weder getunt noch zurückgerollt (S3-Apply-Loop, geschützte Unit).
        #[arg(long = "approve-restart", value_name = "SERVICE")]
        approve_restart: Vec<String>,
        /// Agentenunabhängiger Completion-Trigger: Shell-Kommando, das nach
        /// Abschluss des Laufs ausgeführt wird (weckt den orchestrierenden
        /// Agenten oder erledigt Nacharbeit — funktioniert mit jeder
        /// Agenten-Runtime). Alternative: Env AGENTGUARD_ON_COMPLETE.
        #[arg(long = "on-complete", value_name = "CMD")]
        on_complete: Option<String>,
        /// Result-JSON in diese Datei schreiben
        /// (Default: ~/.local/state/agentguard/tune-result.json)
        #[arg(long = "result-file", value_name = "PATH")]
        result_file: Option<String>,
        /// Detached ausführen (setsid): sofort zurückkehren, der Lauf läuft
        /// unabhängig vom aufrufenden Agenten/der Session weiter.
        #[arg(long)]
        detach: bool,
        /// Feste Vorgaben, die auf jeden Fall gesetzt bleiben (mehrfach
        /// angebbar, z. B. --require --max-context=131072 --require --kv=int8
        /// --require --effort=high). Gepinnte Parameter werden nie geswept;
        /// unbekannte Flags brechen den Lauf ab, bevor etwas geschrieben wird.
        #[arg(long = "require", value_name = "FLAG=***", allow_hyphen_values = true)]
        require: Vec<String>,
        /// Sweept NUR diese Parameter (kommagetrennt, z. B.
        /// --only --spec,--prefill). Gezielter Mini-Sweep statt Blindem Full-
        /// Run (Lehre 09.12.: 151 Trials → 0 verifizierte Gewinne). Unbekannte
        /// Flags brechen ab, bevor etwas geschrieben wird.
        #[arg(long, value_name = "FLAGS", value_delimiter = ',', allow_hyphen_values = true)]
        only: Vec<String>,
        /// 1.2.1: KV-Trade-off (Sub-int8: k8v4/q4_0) automatisch übernehmen,
        /// wenn Needle+Logik passen und echter Decode-Gewinn (> 5 %) da ist.
        /// Ohne Flag: nur Vorschlag mit Zahlen — Entscheidung via --require.
        #[arg(long = "allow-kv-tradeoff")]
        allow_kv_tradeoff: bool,
    },
    /// Tuneable-Parameter-Registry pro Engine listen (Flags, Werte, Bedeutung).
    Params {
        #[arg(long, default_value = "strata")]
        engine: String,
    },
    /// TX-Audit: Live-Profil vs. Transaktions-Log, verwaiste Snapshots,
    /// dirty-Warnung + Restore-Empfehlung (rein lesend, Exit 2 bei Befund).
    Audit {
        #[arg(long, default_value = "")]
        profile: String,
        #[arg(long, default_value = "")]
        log: String,
    },
    /// Modell-Empfehlung nach Hardware (F2-A): Fit-Ranking aus
    /// catalog::rank_models, optional nach Task/Qualität gefiltert.
    /// Rein lesend — kein Live-Service wird angefasst.
    Models {
        /// Task: chat, coding, reasoning, documents, vision, translation, agent
        #[arg(long, default_value = "")]
        task: String,
        /// Qualitätspräferenz: balanced, high, speed
        #[arg(long, default_value = "balanced")]
        quality: String,
        /// Kontextfenster für die KV-Schätzung
        #[arg(long, default_value_t = 131072)]
        ctx: usize,
        /// Anzahl Empfehlungen
        #[arg(long, default_value_t = 5)]
        limit: usize,
        /// Nur die n-te erkannte GPU (0-basiert) für die Fit-Rechnung nutzen
        #[arg(long)]
        gpu: Option<usize>,
    },
    /// Export combined report
    Report {
        #[arg(long, default_value = "json")]
        format: String,
        #[arg(long, default_value = "agentguard.db")]
        db: String,
    },
    /// Validate an offline Ed25519 license key and print the feature matrix.
    /// If --key points to a signed license file, it is imported and stored as the active license.
    License {
        #[arg(long)]
        key: Option<String>,
    },
    /// Import a signed license file and store it as the active license (offline validation).
    LicenseImport {
        #[arg(long)]
        key: String,
    },
    /// Vendor tool: issue a signed offline license (private key stays local)
    LicenseIssue {
        #[arg(long)]
        tier: String,
        #[arg(long, default_value = "device-1")]
        device: String,
        #[arg(long, default_value = "keys/license.key")]
        key_file: String,
        #[arg(long, default_value = "365")]
        days: u64,
    },
    /// Download, verify and install a signed update (Ed25519 manifest + SHA-256 artifacts)
    Update {
        #[arg(long, default_value = "")]
        url: String,
        #[arg(long, default_value = "stable")]
        channel: String,
        #[arg(long, default_value = "updates")]
        install_dir: String,
        /// Trusted Ed25519 public key (hex). If omitted, trust-on-first-use via /public_key.
        #[arg(long)]
        public_key: Option<String>,
        #[arg(long)]
        rollback: bool,
    },
    /// Wizard (S1): "Ich habe einen PC — was passt?" Hardware -> passende Modelle + Engine
    Wizard {
        #[arg(long)]
        task: Option<String>,
        #[arg(long)]
        quality: Option<String>,
        #[arg(long, default_value = "8192")]
        ctx: usize,
        #[arg(long, default_value = "5")]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Compare (S2): Aktueller Stand vs. Katalog-Alternativen
    Compare {
        #[arg(long)]
        task: Option<String>,
        #[arg(long, default_value = "8192")]
        ctx: usize,
        #[arg(long)]
        json: bool,
    },
    /// Kostenmodell: lokale Inferenz vs. Cloud-API (€)
    Cost {
        #[arg(long)]
        kwh: Option<f64>,
        #[arg(long)]
        watts: Option<f64>,
        #[arg(long)]
        hours: Option<f64>,
        #[arg(long)]
        price: Option<f64>,
        #[arg(long)]
        months: Option<f64>,
        #[arg(long)]
        tps: Option<f64>,
        #[arg(long)]
        cloud_price: Option<f64>,
        #[arg(long)]
        json: bool,
    },
    /// Doctor: Drift-Analyse + Regel-Checks aus der Benchmark-Historie
    Doctor {
        #[arg(long, default_value = "agentguard.db")]
        db: String,
        #[arg(long, default_value = "15.0")]
        threshold: f64,
        #[arg(long)]
        json: bool,
    },
    /// Optimierungs-Vorschläge als Dry-Run: was ändern, warum (Beweise), wie messen, wie rollen
    Optimize {
        #[arg(long)]
        json: bool,
    },
}

/// Agentenunabhängiger Completion-Trigger: Result-JSON in eine stabile Datei
/// schreiben und das Weck-Kommando des Orchestrators ausführen (falls
/// angegeben). Unabhängig von jeder Agenten-Runtime — funktioniert mit Hermes,
/// Claude Code, OpenCode, Codex & Co., weil Dateisystem + Shell genügen.
fn finish_tune_run(res_json: &str, result_file: Option<&str>, on_complete: Option<&str>) {
    println!("{res_json}");
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    let default_path = format!("{home}/.local/state/agentguard/tune-result.json");
    let path = result_file.map(|s| s.to_string()).unwrap_or(default_path);
    if let Some(parent) = std::path::Path::new(&path).parent() {
        std::fs::create_dir_all(parent).ok();
    }
    match std::fs::write(&path, res_json) {
        Ok(()) => eprintln!("result file: {path}"),
        Err(e) => eprintln!("result file not writable ({path}): {e}"),
    }
    if let Some(cmd) = on_complete.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        eprintln!("on-complete trigger: {cmd}");
        match std::process::Command::new("sh").args(["-c", cmd]).status() {
            Ok(st) => eprintln!("on-complete exit: {:?}", st.code()),
            Err(e) => eprintln!("on-complete failed: {e}"),
        }
    }
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    match cli.command {
        Command::Scan => {
            match load_license(None) {
                Some(l) if agentguard_core::license::feature_allowed(&l, "cli") => {}
                _ => { eprintln!("feature 'cli' requires a Starter license (19 EUR). Run: agentguard license-import --key <file>"); std::process::exit(1); }
            }
            println!("{}", serde_json::to_string_pretty(&hardware::scan()).unwrap());
        }
        Command::Providers => {
            match load_license(None) {
                Some(l) if agentguard_core::license::feature_allowed(&l, "cli") => {}
                _ => { eprintln!("feature 'cli' requires a Starter license (19 EUR). Run: agentguard license-import --key <file>"); std::process::exit(1); }
            }
            let mut out = Vec::new();
            for a in all_adapters() {
                out.push(serde_json::json!({
                    "name": a.name(),
                    "status": a.detect().unwrap_or_else(|e| agentguard_providers::ProviderStatus { name: a.name().to_string(), found: false, version: None, endpoint: None, detected_via: vec![format!("error: {e:?}")] }),
                    "health": a.health_check().unwrap_or_else(|e| agentguard_providers::HealthStatus { provider: a.name().to_string(), ok: false, latency_ms: None, details: format!("{e:?}") }),
                }));
            }
            println!("{}", serde_json::to_string_pretty(&out).unwrap());
        }
        Command::Bench { host, port, model, prompt_tokens, max_output_tokens, pause, stress, context_tokens, db } => {
            match load_license(None) {
                Some(l) if agentguard_core::license::feature_allowed(&l, "benchmark_engine") => {}
                _ => { eprintln!("feature 'benchmark_engine' requires an Advanced license (79 EUR). Run: agentguard license --key <file>"); std::process::exit(1); }
            }
            let target = BenchmarkTarget { provider: "local".into(), host, port, path: "/v1/chat/completions".into(), model };
            if stress {
                // Valider Stress-Needle-Lauf: reine Messung — keine Restarts,
                // keine Config-Änderungen, kein DB-Eintrag (Diagnostik-Tool).
                match agentguard_core::benchmark::run_stress_benchmark(&target, context_tokens, max_output_tokens, 300_000) {
                    Ok(run) => {
                        println!("{}", serde_json::to_string_pretty(&run).unwrap());
                        println!(
                            "needle_hit={} logic_hit={} decode_tps={:.1} prefill_tps={:.0} ttft_ms={:.0} prompt_tokens_est={}",
                            run.needle_hit, run.logic_hit, run.decode_tps, run.prefill_tps, run.ttft_ms, run.prompt_tokens_est
                        );
                    }
                    Err(e) => eprintln!("stress benchmark failed: {e}"),
                }
                return;
            }
            let run_result = if pause {
                run_benchmark_paused(&target, prompt_tokens, max_output_tokens, 60_000)
            } else {
                run_benchmark(&target, prompt_tokens, max_output_tokens, 60_000)
            };
            match run_result {
                Ok(run) => {
                    let pool = history::init_history(&db).await.expect("db init");
                    history::record(&pool, &run).await.expect("record");
                    println!("{}", serde_json::to_string_pretty(&run).unwrap());
                }
                Err(e) => eprintln!("benchmark failed: {e}"),
            }
        }
        Command::Baseline { model, llama_server, port, gpu, ctx, stop_services, prompt_tokens, max_output_tokens, db } => {
            match load_license(None) {
                Some(l) if agentguard_core::license::feature_allowed(&l, "benchmark_engine") => {}
                _ => { eprintln!("feature 'benchmark_engine' requires an Advanced license (79 EUR). Run: agentguard license --key <file>"); std::process::exit(1); }
            }
            let cfg = BaselineConfig {
                model_path: model,
                llama_server,
                port,
                gpu_index: gpu,
                ctx_size: ctx,
                stop_services: stop_services.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
            };
            match run_baseline(&cfg, prompt_tokens, max_output_tokens) {
                Ok(run) => {
                    let pool = history::init_history(&db).await.expect("db init");
                    history::record(&pool, &run).await.expect("record");
                    println!("{}", serde_json::to_string_pretty(&run).unwrap());
                }
                Err(e) => eprintln!("baseline failed: {e}"),
            }
        }
        // Tuneable-Parameter-Registry listen (F4: users need to know which
        // flags exist before they can pin them with --require).
        Command::Params { engine } => {
            let ps = agentguard_core::params::params_for(&engine);
            if ps.is_empty() {
                eprintln!("Unbekannte Engine '{engine}' — verfügbar: strata, llama.cpp, ollama");
                std::process::exit(1);
            }
            for p in ps {
                println!("{:<26} {:<6} {:<30} {}", p.flag, p.value_type, p.candidates.join("|"), p.meaning);
            }
        }
        // B1: TX-Audit — dirty Profil / verwaiste Snapshots erkennen,
        // bevor der nächste Lauf sie überschreibt. Rein lesend.
        Command::Audit { profile, log } => {
            let prof = if profile.is_empty() {
                agentguard_core::tuning::detect_engine().config_path.unwrap_or_default()
            } else {
                profile
            };
            if prof.is_empty() {
                eprintln!("Kein Strata-Profil gefunden");
                std::process::exit(1);
            }
            let lp = if log.is_empty() { agentguard_core::transaction::default_log_path() } else { log };
            match agentguard_core::transaction::doctor(&prof, &lp) {
                Ok(rep) => {
                    print!("{}", rep.render());
                    if rep.dirty || !rep.orphan_snapshots.is_empty() {
                        std::process::exit(2);
                    }
                }
                Err(e) => { eprintln!("doctor: {e}"); std::process::exit(1); }
            }
        }
        // F2-A: Modell-Empfehlung aus Hardware-Fit — read-only Ranking,
        // kein Live-Service-Tausch, kein Restart.
        Command::Models { task, quality, ctx, limit, gpu } => {
            const QUALITIES: [&str; 3] = ["balanced", "high", "speed"];
            const TASKS: [&str; 7] = ["chat", "coding", "reasoning", "documents", "vision", "translation", "agent"];
            if !QUALITIES.contains(&quality.as_str()) {
                eprintln!("Unbekannte Qualität '{quality}' — verfügbar: {}", QUALITIES.join(", "));
                std::process::exit(1);
            }
            if !task.is_empty() && !TASKS.contains(&task.as_str()) {
                eprintln!("Unbekannter Task '{task}' — verfügbar: {}", TASKS.join(", "));
                std::process::exit(1);
            }
            let mut hw = agentguard_core::hardware::scan();
            if let Some(idx) = gpu {
                if idx >= hw.gpus.len() {
                    eprintln!("GPU {idx} nicht gefunden (erkannt: {})", hw.gpus.len());
                    std::process::exit(1);
                }
                let g = hw.gpus.remove(idx);
                hw.gpus = vec![g];
            }
            let task_opt = if task.is_empty() { None } else { Some(task.as_str()) };
            let ranked = agentguard_core::catalog::rank_models(&hw, task_opt, ctx, &quality, limit);
            if ranked.is_empty() {
                println!("Kein Modell passt in dieses System (ctx={ctx}, Qualität={quality}, limit={limit}).");
                return;
            }
            println!("Hardware-Fit-Ranking (ctx={ctx}, Qualität={quality}):\n");
            println!("{:<36} {:<9} {:<6} {:>6} {:>6} {:>6} {:>6}  Fit", "Modell", "Familie", "Quant", "GB", "KV", "Ges", "Score");
            for r in &ranked {
                let fit = if r.fits_gpu { "GPU" } else if r.fits_offload { "RAM-Offload" } else { "—" };
                println!("{:<36} {:<9} {:<6} {:>6.1} {:>6.1} {:>6.1} {:>6.0}  {fit}",
                    r.model_id, r.family, r.quant, r.weight_gb, r.kv_gb, r.total_gb, r.score);
                if !r.task_match && !task.is_empty() {
                    println!("    ⚠ Task-Mismatch: nicht für '{task}' optimiert");
                }
                for n in r.notes.iter().take(2) {
                    println!("    · {n}");
                }
            }
        }
        Command::Tune { model, port, ctx, ngl, prompt_tokens, stress_tokens, max_output, gpu, passes, engine, mode, apply, rollback, approve_restart, on_complete, result_file, detach, require, only, allow_kv_tradeoff } => {
            match load_license(None) {
                Some(l) if agentguard_core::license::feature_allowed(&l, "auto_optimization") => {}
                _ => { eprintln!("feature 'auto_optimization' requires a Pro license (129 EUR). Run: agentguard license --key <file>"); std::process::exit(1); }
            }
            if gpu != "1" {
                eprintln!("tune reference must run on GPU 1 (got --gpu {gpu}). Refusing to drift off GPU 1.");
                std::process::exit(1);
            }
            // Completion-Trigger auflösen: CLI-Flag oder Env (agentenunabhängig).
            let on_complete = on_complete
                .or_else(|| std::env::var("AGENTGUARD_ON_COMPLETE").ok())
                .filter(|s| !s.trim().is_empty());
            // Agentenunabhängiger Detach: Selbst-Re-Exec über setsid, damit der
            // Lauf Agenten-Timeouts / Backend-Restart-Fenster übersteht. Das
            // Ergebnis landet in der Result-Datei, --on-complete weckt jeden
            // Orchestrator — unabhängig von der Agenten-Runtime.
            if detach {
                let exe = match std::env::current_exe() {
                    Ok(e) => e,
                    Err(e) => { eprintln!("detach failed (current_exe): {e}"); std::process::exit(1); }
                };
                let args: Vec<String> = std::env::args().skip(1).filter(|a| a != "--detach").collect();
                let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
                let log_path = format!("{home}/.local/state/agentguard/tune-detach.log");
                if let Some(parent) = std::path::Path::new(&log_path).parent() {
                    std::fs::create_dir_all(parent).ok();
                }
                let logf = match std::fs::OpenOptions::new().create(true).append(true).open(&log_path) {
                    Ok(f) => f,
                    Err(e) => { eprintln!("detach failed (log {log_path}): {e}"); std::process::exit(1); }
                };
                let mut c = std::process::Command::new("setsid");
                c.arg(exe).args(&args).stdin(std::process::Stdio::null());
                if let Ok(fc) = logf.try_clone() {
                    c.stdout(std::process::Stdio::from(fc));
                }
                c.stderr(std::process::Stdio::from(logf));
                match c.spawn() {
                    Ok(child) => {
                        println!("detached run started (pid {}), log: {log_path}", child.id());
                        return;
                    }
                    Err(e) => { eprintln!("detach failed (setsid): {e}"); std::process::exit(1); }
                }
            }
            // S3-Apply-Loop: explizite Freigabe pro Service-Restart + Audit-Log.
            let policy = agentguard_core::tuning::RestartPolicy::new(&approve_restart);
            let log_path = agentguard_core::transaction::default_log_path();
            if engine == "strata" {
                if rollback {
                    let info = agentguard_core::tuning::detect_engine();
                    let profile = info.config_path.clone().unwrap_or_default();
                    if profile.is_empty() {
                        eprintln!("no strata profile found to roll back");
                        std::process::exit(1);
                    }
                    match agentguard_core::tuning::rollback_strata(&profile, "127.0.0.1", 8280, &policy) {
                        Ok(true) => println!("strata profile rolled back to .agentguard-bak"),
                        Ok(false) => { eprintln!("strata rollback failed"); std::process::exit(1); }
                        Err(e) => { eprintln!("strata rollback: {e}"); std::process::exit(1); }
                    }
                    return;
                }
                let info = agentguard_core::tuning::detect_engine();
                let profile = info.config_path.clone().unwrap_or_default();
                if profile.is_empty() { eprintln!("no strata profile found"); std::process::exit(1); }
                if info.model.is_empty() {
                    eprintln!("strata profile gefunden, aber Endpoint 127.0.0.1:8280 antwortet nicht — strata zuerst starten (systemctl start strata.service oder Launcher)");
                    std::process::exit(1);
                }
                let mut candidates = agentguard_core::params::candidates_for(&mode, "strata");
                // Fix3 (09.12.): --only-Filter — gezielter Mini-Sweep; führende
                // Bindestriche optional (--spec == spec). Unbekanntes Flag →
                // Abbruch VOR jedem Profil-Write.
                if !only.is_empty() {
                    let norm: Vec<String> = only.iter().map(|o| o.trim_start_matches('-').to_string()).collect();
                    candidates.retain(|k, _| norm.iter().any(|o| o == k.trim_start_matches('-')));
                    if candidates.is_empty() {
                        let all = agentguard_core::params::candidates_for(&mode, "strata");
                        let known: Vec<&str> = all.keys().map(|k| k.as_str()).collect();
                        eprintln!("--only '{}' matchte kein Strata-Parameter — bekannt: {}", only.join(","), known.join(","));
                        std::process::exit(1);
                    }
                }
                // F4: Pins parsen (--require --flag=*** — vor dem Lauf
                // validiert; tune_strata prüft die Flags gegen die Registry).
                let mut pins = std::collections::HashMap::new();
                for r in &require {
                    match r.split_once('=') {
                        Some((flag, value)) if flag.starts_with("--") && !value.is_empty() => {
                            pins.insert(flag.to_string(), value.to_string());
                        }
                        _ => { eprintln!("--require '{r}' ungültig — Format: --require --flag=***"); std::process::exit(1); }
                    }
                }
                match agentguard_core::tuning::tune_strata(&profile, "127.0.0.1", 8280, &info.model, &candidates, &pins, stress_tokens, max_output, passes, apply, allow_kv_tradeoff, &policy, Some(&log_path)) {
                    Ok(res) => {
                        if !res.summary_card.is_empty() { println!("{}", res.summary_card); }
                        let json = serde_json::to_string_pretty(&res).unwrap();
                        finish_tune_run(&json, result_file.as_deref(), on_complete.as_deref());
                    }
                    Err(e) => { eprintln!("{e}"); std::process::exit(1); }
                }
                return;
            }
            if engine == "ollama" {
                // Free GPU 1 by stopping the vision instance that shares it.
                let pid = agentguard_core::tuning::running_llama_pid();
                let service = agentguard_core::tuning::service_for_pid(pid);
                if let Some(svc) = &service {
                    eprintln!("stopping {svc} (pid {pid}) to free GPU 1 for the ollama sweep");
                    let _ = std::process::Command::new("sudo").args(["systemctl", "stop", svc]).output();
                    std::thread::sleep(std::time::Duration::from_secs(2));
                }
                let model = if model.is_empty() { "qwen2.5:3b".to_string() } else { model.clone() };
                let mut base = std::collections::HashMap::new();
                base.insert("num_ctx".to_string(), ctx.to_string());
                let candidates = agentguard_core::params::candidates_for(&mode, "ollama");
                let res = agentguard_core::tuning::tune_ollama(&model, "127.0.0.1", 11434, &base, &candidates, passes, Some(&log_path));
                if let Some(svc) = &service {
                    // VRAM-Guard: Ollama-Keepalive-Reservierung lösen, bevor die
                    // Vision-Instanz neu startet (Lehre 2026-12-08: Keepalive
                    // blockt VRAM -> Vision-Service startet nicht).
                    let _ = std::process::Command::new("ollama").args(["stop", &model]).output();
                    std::thread::sleep(std::time::Duration::from_secs(2));
                    eprintln!("restoring {svc}");
                    let _ = std::process::Command::new("sudo").args(["systemctl", "start", svc]).output();
                }
                let json = serde_json::to_string_pretty(&res).unwrap();
                finish_tune_run(&json, result_file.as_deref(), on_complete.as_deref());
                return;
            }
            // llama.cpp path
            let engine_info = agentguard_core::tuning::detect_llama();
            let model = if model.is_empty() { engine_info.model.clone() } else { model.clone() };
            if model.is_empty() {
                eprintln!("no running llama instance found and no --model given. Start one or pass --model.");
                std::process::exit(1);
            }
            let pid = agentguard_core::tuning::running_llama_pid();
            let service = agentguard_core::tuning::service_for_pid(pid);
            if let Some(svc) = &service {
                eprintln!("stopping detected service {svc} (pid {pid}) for a clean sweep");
                let _ = std::process::Command::new("sudo").args(["systemctl", "stop", svc]).output();
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
            let mut base = std::collections::HashMap::new();
            base.insert("-m".to_string(), model.clone());
            base.insert("--ctx-size".to_string(), ctx.to_string());
            base.insert("-ngl".to_string(), ngl.to_string());
            for (k, v) in &engine_info.params {
                if k == "-m" || k == "--port" || k == "--host" { continue; }
                base.insert(k.clone(), v.clone());
            }
            let candidates = agentguard_core::params::candidates_for(&mode, "llama.cpp");
            let res = agentguard_core::tuning::tune_llama(&model, port, &base, &candidates, prompt_tokens, max_output, &gpu, passes, Some(&log_path));
            if let Some(svc) = &service {
                eprintln!("restoring service {svc}");
                let _ = std::process::Command::new("sudo").args(["systemctl", "start", svc]).output();
            }
            let json = serde_json::to_string_pretty(&res).unwrap();
            finish_tune_run(&json, result_file.as_deref(), on_complete.as_deref());
        }
        Command::LicenseIssue { tier, device, key_file, days } => {
            if !agentguard_core::license::features_for(&tier).iter().any(|f| f == "cli") {
                eprintln!("unknown tier: {tier}");
                std::process::exit(1);
            }
            std::fs::create_dir_all("keys").ok();
            let signer = if let Ok(bytes) = std::fs::read(&key_file) {
                if bytes.len() != 32 { eprintln!("invalid key file length"); std::process::exit(1); }
                let mut arr = [0u8; 32];
                arr.copy_from_slice(&bytes);
                ed25519_dalek::SigningKey::from_bytes(&arr)
            } else {
                eprintln!("WARNING: no key file found — generating staging key (use a proper random key for production)");
                let key = ed25519_dalek::SigningKey::from_bytes(&[7u8; 32]);
                std::fs::write(&key_file, key.to_bytes()).ok();
                key
            };
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
            let lic = agentguard_core::license::License { product: "AgentGuard".into(), tier, device_id: device, issued_at_epoch: now, expires_at_epoch: now + days * 86400 };
            let signed = agentguard_core::license::issue_license(&lic, &signer);
            println!("{}", serde_json::to_string_pretty(&signed).unwrap());
            eprintln!("public key for verification: {}", signer.verifying_key().to_bytes().iter().map(|b| format!("{b:02x}")).collect::<String>());
        }
        Command::License { key } => {
            match key {
                Some(path) => {
                    match load_license(Some(&path)) {
                        Some(l) => {
                            println!("license valid: tier {}, features: {:?}", l.license.tier, agentguard_core::license::features_for(&l.license.tier));
                            println!("active license imported from {path}");
                        }
                        None => println!("no valid license found at {path}"),
                    }
                }
                None => {
                    match load_license(None) {
                        Some(l) => {
                            println!("active license: tier {}, features: {:?}", l.license.tier, agentguard_core::license::features_for(&l.license.tier));
                            println!("stored at: {}", agentguard_core::license::default_license_path());
                        }
                        None => println!("no active license found. Starter features only. Run: agentguard license-import --key <signed-license.json>"),
                    }
                }
            }
        }
        Command::LicenseImport { key } => {
            let hb = hex_bytes(TRUSTED_LICENSE_KEY);
            let mut arr = [0u8; 32];
            arr.copy_from_slice(&hb);
            let vk = match ed25519_dalek::VerifyingKey::from_bytes(&arr) {
                Ok(k) => k,
                Err(_) => { eprintln!("embedded vendor key invalid"); std::process::exit(1); }
            };
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
            let text = std::fs::read_to_string(&key)
                .map_err(|e| eprintln!("cannot read license file {key}: {e}"))
                .unwrap_or_else(|_| std::process::exit(1));
            match agentguard_core::license::import_license(&text, &vk, now) {
                Ok(signed) => {
                    if let Err(e) = agentguard_core::license::save_license(&signed) {
                        eprintln!("{e}"); std::process::exit(1);
                    }
                    println!("license imported and stored: tier {}, expires {}", signed.license.tier, signed.license.expires_at_epoch);
                    println!("features: {:?}", agentguard_core::license::features_for(&signed.license.tier));
                }
                Err(e) => {
                    eprintln!("license import failed: {e}");
                    std::process::exit(1);
                }
            }
        }
        Command::Update { url, channel, install_dir, public_key, rollback } => {
            match load_license(None) {
                Some(l) if agentguard_core::license::feature_allowed(&l, "auto_updates") => {}
                _ => { eprintln!("feature 'auto_updates' requires a Pro license (129 EUR). Run: agentguard license-import --key <file>"); std::process::exit(1); }
            }
            if rollback {
                let prev = std::fs::read_to_string(format!("{install_dir}/previous_version")).unwrap_or_default();
                if prev.is_empty() { eprintln!("no previous version to roll back to"); std::process::exit(1); }
                std::fs::write(format!("{install_dir}/current_version"), &prev).ok();
                println!("rolled back to {prev}");
                return;
            }
            // Ohne --url: verschlüsselt eingebetteter Update-Endpunkt (IP im Binary, Domain nur als TLS-SNI).
            let (connect_host, tls_name, port, base_path, https) = if url.is_empty() {
                let ep = agentguard_core::endpoint::decode_update_endpoint().unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(1); });
                (ep.ip.clone(), ep.ip, ep.port, ep.path, true)
            } else {
                let https = url.starts_with("https://");
                let rest = url.strip_prefix("http://").or_else(|| url.strip_prefix("https://")).unwrap_or(&url).to_string();
                let (hostport, base_path) = match rest.split_once('/') {
                    Some((hp, p)) => (hp.to_string(), format!("/{}", p.trim_end_matches('/'))),
                    None => (rest.to_string(), String::new()),
                };
                let (host, port) = match hostport.split_once(':') {
                    Some((h, p)) => (h.to_string(), p.parse::<u16>().unwrap_or(if https { 443 } else { 8790 })),
                    None => (hostport.clone(), if https { 443 } else { 8790 }),
                };
                (host.clone(), host, port, base_path, https)
            };
            let fetch = |path: &str, timeout: u64| -> Result<(u16, Vec<u8>), String> {
                if https {
                    agentguard_core::http::https_get_bytes(&connect_host, &tls_name, port, path, timeout)
                } else {
                    agentguard_core::http::http_get_bytes(&connect_host, port, path, timeout)
                }
            };
            let manifest_text = match fetch(&format!("{base_path}/manifest/{channel}"), 10_000) {
                Ok((200, body)) => String::from_utf8_lossy(&body).to_string(),
                Ok((status, _)) => { eprintln!("manifest fetch failed: HTTP {status}"); std::process::exit(1); }
                Err(e) => { eprintln!("manifest fetch failed: {e}"); std::process::exit(1); }
            };
            let signed: agentguard_core::update::SignedManifest = match serde_json::from_str(&manifest_text) {
                Ok(s) => s,
                Err(e) => { eprintln!("invalid manifest JSON: {e}"); std::process::exit(1); }
            };
            let key_hex = match public_key {
                Some(k) => k,
                None => DEFAULT_UPDATER_KEY.to_string(),
            };
            let hb = hex_bytes(&key_hex);
            if hb.len() == 32 {
                let mut key_bytes = [0u8; 32];
                key_bytes.copy_from_slice(&hb);
                let vk = match ed25519_dalek::VerifyingKey::from_bytes(&key_bytes) {
                    Ok(k) => k,
                    Err(e) => { eprintln!("invalid public key: {e}"); std::process::exit(1); }
                };
                if let Err(e) = agentguard_core::update::verify_signature(&signed, &vk) {
                    eprintln!("UPDATE REFUSED: {e}");
                    std::process::exit(1);
                }
            } else {
                eprintln!("UPDATE REFUSED: invalid public key format");
                std::process::exit(1);
            }
            let current = std::fs::read_to_string(format!("{install_dir}/current_version")).unwrap_or_else(|_| "0.0.0".into());
            if !agentguard_core::update::version_allowed(&current, &signed.manifest.version) {
                eprintln!("UPDATE REFUSED: downgrade from {current} to {} blocked", signed.manifest.version);
                std::process::exit(1);
            }
            std::fs::create_dir_all(format!("{install_dir}/{}", signed.manifest.version)).ok();
            for artifact in &signed.manifest.artifacts {
                let (status, body) = fetch(&format!("{base_path}/artifact/{}", artifact.name), 30_000).unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(1); });
                if status != 200 { eprintln!("artifact fetch failed: HTTP {status}"); std::process::exit(1); }
                if (body.len() as u64) != artifact.size {
                    eprintln!("UPDATE REFUSED: artifact size mismatch for {} (expected {}, got {})", artifact.name, artifact.size, body.len());
                    std::process::exit(1);
                }
                if !agentguard_core::update::verify_artifact(&body, &artifact.sha256) {
                    eprintln!("UPDATE REFUSED: artifact hash mismatch for {}", artifact.name);
                    std::process::exit(1);
                }
                std::fs::write(format!("{install_dir}/{}/{}", signed.manifest.version, artifact.name), &body).ok();
            }
            std::fs::write(format!("{install_dir}/previous_version"), &current).ok();
            std::fs::write(format!("{install_dir}/current_version"), &signed.manifest.version).ok();
            println!("update installed: {} (channel {}, {} artifacts, signature verified)", signed.manifest.version, signed.manifest.channel, signed.manifest.artifacts.len());
        }
        Command::Report { format, db } => {
            match load_license(None) {
                Some(l) if agentguard_core::license::feature_allowed(&l, "json_report") => {}
                _ => { eprintln!("feature 'json_report' requires a Starter license (19 EUR). Run: agentguard license-import --key <file>"); std::process::exit(1); }
            }
            let hw = serde_json::to_value(hardware::scan()).unwrap();
            let mut providers = Vec::new();
            for a in all_adapters() {
                let status = a.detect().unwrap_or_else(|e| agentguard_providers::ProviderStatus { name: a.name().to_string(), found: false, version: None, endpoint: None, detected_via: vec![format!("error: {e:?}")] });
                let health = a.health_check().unwrap_or_else(|e| agentguard_providers::HealthStatus { provider: a.name().to_string(), ok: false, latency_ms: None, details: format!("{e:?}") });
                providers.push(serde_json::json!({"name": a.name(), "status": status, "health": health}));
            }
            let benches = match history::init_history(&db).await {
                Ok(pool) => history::fetch(&pool, 50).await.unwrap_or_default(),
                Err(_) => vec![],
            };
            match format.as_str() {
                "json" => println!("{}", report::report_json(&hw, &providers, &benches)),
                "html" => println!("{}", report::report_html(&hw, &providers, &benches)),
                _ => println!("{}", report::report_markdown(&hw, &providers, &benches)),
            }
        }
        Command::Wizard { task, quality, ctx, limit, json } => {
            match load_license(None) {
                Some(l) if agentguard_core::license::feature_allowed(&l, "model_calculator") => {}
                _ => { eprintln!("feature 'model_calculator' erfordert eine Basic-Lizenz (39 EUR). Aufruf: agentguard license-import --key <datei>"); std::process::exit(1); }
            }
            let task = match task {
                Some(t) => Some(t),
                None => {
                    eprint!("Wofür möchtest du KI nutzen? (chat/coding/reasoning/documents/vision/translation/agent, Enter = allgemein): ");
                    let mut s = String::new();
                    let _ = std::io::stdin().read_line(&mut s);
                    let t = s.trim().to_string();
                    if t.is_empty() { None } else { Some(t) }
                }
            };
            let quality = match quality {
                Some(q) => q,
                None => {
                    eprint!("Qualitäts-Priorität? (high/balanced/speed, Enter = balanced): ");
                    let mut s = String::new();
                    let _ = std::io::stdin().read_line(&mut s);
                    let q = s.trim().to_string();
                    if q.is_empty() { "balanced".to_string() } else { q }
                }
            };
            let hw = hardware::scan();
            let fits = agentguard_core::catalog::rank_models(&hw, task.as_deref(), ctx, &quality, limit);
            let (engine, alternatives, reasons) = agentguard_core::catalog::recommend_engine(&hw, task.as_deref(), false);
            if json {
                println!("{}", serde_json::to_string_pretty(&serde_json::json!({
                    "hardware": hw,
                    "task": task,
                    "quality": quality,
                    "ctx": ctx,
                    "fits": fits,
                    "engine": {"primary": engine, "alternatives": alternatives, "reasons": reasons},
                    "basis": agentguard_core::catalog::THEORETICAL,
                })).unwrap());
                return;
            }
            println!("=== AgentGuard-Wizard: Was passt auf deinen PC? ===");
            let hint = fits.first().map(|f| f.weight_gb);
            for g in &hw.gpus {
                println!("GPU: {}", agentguard_core::catalog::gpu_line(g, hint));
            }
            println!("RAM: {} MB gesamt, {} MB verfügbar", hw.ram.total_mb, hw.ram.available_mb);
            if fits.is_empty() {
                println!("Kein Modell passt auf diese Hardware. Tipps: --ctx 4096 (kleinerer Kontext) oder CPU-Offload über llama.cpp (langsamer).");
            } else {
                println!("\nTop-{0}-Empfehlungen (Score 0-100; Basis: {1}):", fits.len(), agentguard_core::catalog::THEORETICAL);
                for (i, f) in fits.iter().enumerate() {
                    println!("{}. {} [{}] — {:.1} GB Gewichte + {:.1} GB KV = {:.1} GB (Budget {:.1} GB), Score {:.0}", i + 1, f.model, f.quant, f.weight_gb, f.kv_gb, f.total_gb, f.budget_gb, f.score);
                    if f.fits_offload && !f.fits_gpu { println!("   Hinweis: benötigt CPU-Offload (langsamer)"); }
                    if !f.task_match && task.is_some() { println!("   Hinweis: keine Task-Treffer für '{}'", task.clone().unwrap_or_default()); }
                }
            }
            println!("\nEmpfohlene Engine: {engine}");
            for reason in &reasons { println!("  - {reason}"); }
            if !alternatives.is_empty() { println!("Alternativen: {}", alternatives.join(", ")); }
            println!("\nNächste Schritte: agentguard compare (Alternativen), agentguard cost --tps <gemessen>, agentguard tune (Runtime-Optimierung).");
        }
        Command::Compare { task, ctx, json } => {
            match load_license(None) {
                Some(l) if agentguard_core::license::feature_allowed(&l, "recommendations") => {}
                _ => { eprintln!("feature 'recommendations' erfordert eine Basic-Lizenz (39 EUR). Aufruf: agentguard license-import --key <datei>"); std::process::exit(1); }
            }
            let info = agentguard_core::tuning::detect_engine();
            let hw = hardware::scan();
            let fits = agentguard_core::catalog::rank_models(&hw, task.as_deref(), ctx, "balanced", 10);
            let current_entry = if info.model.is_empty() { None } else { agentguard_core::catalog::search(&info.model).first().cloned() };
            if json {
                println!("{}", serde_json::to_string_pretty(&serde_json::json!({
                    "current": {"engine": info.engine, "model": info.model, "config_path": info.config_path},
                    "current_catalog_entry": current_entry,
                    "alternatives": fits,
                    "basis": agentguard_core::catalog::THEORETICAL,
                })).unwrap());
                return;
            }
            println!("=== Vergleich: aktueller Stand vs. Katalog ===");
            if info.engine.is_empty() {
                println!("Keine lokale Engine erkannt (strata/llama.cpp/ollama). Starte eine oder nutze 'agentguard wizard'.");
            } else {
                println!("Läuft: engine={} model='{}' config={}", info.engine, info.model, info.config_path.unwrap_or_else(|| "-".into()));
                match &current_entry {
                    Some(e) => println!("Katalog-Eintrag: {} ({}B Parameter, Tasks: {})", e.name, e.params_b, e.tasks.join("/")),
                    None => println!("Katalog-Eintrag: nicht gefunden — Modell '{}' steht nicht im Katalog; verlasse dich auf eigene Messwerte ('agentguard bench').", info.model),
                }
            }
            println!("\nTop-Alternativen für deine Hardware (Basis: {}):", agentguard_core::catalog::THEORETICAL);
            if fits.is_empty() { println!("Keine Alternative passt."); }
            for (i, f) in fits.iter().enumerate().take(5) {
                println!("{}. {} [{}] {:.1} GB gesamt, Score {:.0}{}", i + 1, f.model, f.quant, f.total_gb, f.score, if f.fits_offload && !f.fits_gpu { " (Offload)" } else { "" });
            }
            println!("\nHinweis: Katalogwerte sind theoretisch — für verifizierte Vergleiche: agentguard bench.");
        }
        Command::Cost { kwh, watts, hours, price, months, tps, cloud_price, json } => {
            match load_license(None) {
                Some(l) if agentguard_core::license::feature_allowed(&l, "cost_analysis") => {}
                _ => { eprintln!("feature 'cost_analysis' erfordert eine Advanced-Lizenz (79 EUR). Aufruf: agentguard license-import --key <datei>"); std::process::exit(1); }
            }
            let mut profile = agentguard_core::cost::CostProfile::default();
            if let Some(v) = kwh { profile.eur_per_kwh = v; }
            if let Some(v) = watts { profile.watts_under_load = v; }
            if let Some(v) = hours { profile.hours_per_day = v; }
            if let Some(v) = price { profile.hardware_price_eur = v; }
            if let Some(v) = months { profile.amortization_months = v; }
            let tps = match tps {
                Some(t) => Some(t),
                None => match history::init_history("agentguard.db").await {
                    Ok(pool) => history::latest_decode_tps(&pool).await.ok().flatten(),
                    Err(_) => None,
                },
            };
            if json {
                let mut out = serde_json::json!({
                    "profile": profile,
                    "monthly_electricity_eur": agentguard_core::cost::monthly_electricity(&profile),
                    "monthly_amortization_eur": agentguard_core::cost::monthly_amortization(&profile),
                    "monthly_total_eur": agentguard_core::cost::monthly_total(&profile),
                    "decode_tps": tps,
                    "basis": profile.basis,
                });
                if let Some(t) = tps {
                    out["cost_per_million_tokens_eur"] = serde_json::json!(agentguard_core::cost::cost_per_million_tokens(&profile, t));
                    if let Some(cp) = cloud_price {
                        out["cloud_verdict"] = serde_json::to_value(agentguard_core::cost::compare_with_cloud(&profile, t, cp)).unwrap_or_default();
                    }
                }
                println!("{}", serde_json::to_string_pretty(&out).unwrap());
                return;
            }
            println!("=== Kostenmodell: lokal vs. Cloud (Basis: {}) ===", profile.basis);
            println!("Annahmen: {:.2} EUR/kWh, {:.0} W unter Last, {:.1} h/Tag, Hardware {:.0} EUR / {:.0} Monate", profile.eur_per_kwh, profile.watts_under_load, profile.hours_per_day, profile.hardware_price_eur, profile.amortization_months);
            println!("Strom/Monat: {:.2} EUR | Abschreibung/Monat: {:.2} EUR | Gesamt/Monat: {:.2} EUR", agentguard_core::cost::monthly_electricity(&profile), agentguard_core::cost::monthly_amortization(&profile), agentguard_core::cost::monthly_total(&profile));
            match tps {
                Some(t) => {
                    println!("Kosten pro 1 Mio Tokens @ {:.1} tok/s: {:.3} EUR", t, agentguard_core::cost::cost_per_million_tokens(&profile, t));
                    if let Some(cp) = cloud_price {
                        let v = agentguard_core::cost::compare_with_cloud(&profile, t, cp);
                        println!("Cloud-Vergleich @ {:.2} EUR/Mio: lokal spart {:.3} EUR/Mio; Break-Even bei {:.0} Mio Tokens/Monat", cp, v.savings_per_mio, v.breakeven_mio_tokens_month);
                    } else {
                        println!("Tipp: --cloud-price <EUR/Mio-Tokens> für den Vergleich mit einem konkreten Cloud-Angebot.");
                    }
                }
                None => println!("Keine gemessene Decode-Rate (--tps <tok/s> oder zuerst 'agentguard bench' ausführen)."),
            }
            println!("Hinweis: Strom wird als Leistung×Zeit modelliert; echte Messung via 'agentguard bench' + Steckdosenzähler.");
        }
        Command::Doctor { db, threshold, json } => {
            match load_license(None) {
                Some(l) if agentguard_core::license::feature_allowed(&l, "continuous_monitoring") => {}
                _ => { eprintln!("feature 'continuous_monitoring' erfordert eine Pro-Lizenz (129 EUR). Aufruf: agentguard license-import --key <datei>"); std::process::exit(1); }
            }
            let hw = hardware::scan();
            let mut alerts = agentguard_core::rules::check_memory(&hw);
            alerts.extend(agentguard_core::rules::check_temperature());
            let mut run_count = 0usize;
            let mut samples: Vec<(String, i64, f64)> = Vec::new();
            match history::init_history(&db).await {
                Ok(pool) => {
                    let runs = history::fetch(&pool, 500).await.unwrap_or_default();
                    run_count = runs.len();
                    for r in &runs {
                        let key_model = r["model"].as_str().unwrap_or("unknown");
                        let key_prov = r["provider"].as_str().unwrap_or("local");
                        let ts = r["measured_at"].as_i64().unwrap_or(0);
                        if let Some(v) = r["decode_tps"].as_f64() { samples.push((format!("decode_tps:{key_prov}/{key_model}"), ts, v)); }
                        if let Some(v) = r["ttft_ms"].as_f64() { samples.push((format!("ttft_ms:{key_prov}/{key_model}"), ts, v)); }
                    }
                    alerts.extend(agentguard_core::rules::check_drift(&samples, threshold));
                }
                Err(e) => eprintln!("Hinweis: keine Historie verfügbar ({e})"),
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&serde_json::json!({"runs_analyzed": run_count, "threshold_pct": threshold, "alerts": alerts})).unwrap());
                return;
            }
            println!("=== AgentGuard-Doctor: {0} Benchmark-Runs, Drift-Schwelle {1:.0}% ===", run_count, threshold);
            if alerts.is_empty() { println!("Keine Alerts — Speicher, Temperatur und Drift sehen gut aus."); }
            for a in &alerts { println!("[{}] {} — {} ({})", a.severity, a.rule, a.message, a.value); }
            if run_count < 2 { println!("Tipp: Drift-Erkennung braucht mindestens 2 Benchmark-Runs ('agentguard bench')."); }
        }
        Command::Optimize { json } => {
            match load_license(None) {
                Some(l) if agentguard_core::license::feature_allowed(&l, "recommendations") => {}
                _ => { eprintln!("feature 'recommendations' erfordert eine Basic-Lizenz (39 EUR). Aufruf: agentguard license-import --key <datei>"); std::process::exit(1); }
            }
            let hw = hardware::scan();
            let last_decode = match history::init_history("agentguard.db").await {
                Ok(pool) => history::latest_decode_tps(&pool).await.ok().flatten(),
                Err(_) => None,
            };
            let recs = agentguard_core::optimizer::analyze(&hw, last_decode);
            if json {
                println!("{}", serde_json::to_string_pretty(&recs).unwrap());
                return;
            }
            println!("=== AgentGuard-Optimierung: Dry-Run (es wird NICHTS automatisch angewendet; Dienste wie strata.service werden nie automatisch neu gestartet) ===");
            if recs.is_empty() { println!("Keine Optimierungen nötig — deine Konfiguration sieht gut aus."); }
            for (i, r) in recs.iter().enumerate() {
                println!("\n{}. [{}] {} (Stufe: {}, Risiko: {})", i + 1, r.id, r.area, r.stage, r.risk);
                println!("   Ist:       {}", r.current_state);
                println!("   Engpass:   {}", r.bottleneck);
                println!("   Aktion:    {}", r.action);
                println!("   Erwartung: {}", r.expected_effect);
                println!("   Messung:   {}", r.measurement);
                println!("   Rollback:  {}", r.rollback);
                for e in &r.evidence { println!("   Beweis:     {}", e); }
            }
            if !recs.is_empty() {
                println!("\nAnwenden: Vorschläge manuell umsetzen und mit 'agentguard bench' verifizieren. Geschlossener Loop (messen → behalten → rollback): 'agentguard tune' (GPU-1-Schutz, Pro-Lizenz).");
            }
        }
    }
}
