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
        Command::Bench { host, port, model, prompt_tokens, max_output_tokens, pause, db } => {
            match load_license(None) {
                Some(l) if agentguard_core::license::feature_allowed(&l, "benchmark_engine") => {}
                _ => { eprintln!("feature 'benchmark_engine' requires an Advanced license (79 EUR). Run: agentguard license --key <file>"); std::process::exit(1); }
            }
            let target = BenchmarkTarget { provider: "local".into(), host, port, path: "/v1/chat/completions".into(), model };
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
        Command::Tune { model, port, ctx, ngl, prompt_tokens, max_output, gpu, passes, engine, mode, apply, rollback } => {
            match load_license(None) {
                Some(l) if agentguard_core::license::feature_allowed(&l, "auto_optimization") => {}
                _ => { eprintln!("feature 'auto_optimization' requires a Pro license (129 EUR). Run: agentguard license --key <file>"); std::process::exit(1); }
            }
            if gpu != "1" {
                eprintln!("tune reference must run on GPU 1 (got --gpu {gpu}). Refusing to drift off GPU 1.");
                std::process::exit(1);
            }
            if engine == "strata" {
                if rollback {
                    let info = agentguard_core::tuning::detect_engine();
                    let profile = info.config_path.clone().unwrap_or_default();
                    if profile.is_empty() {
                        eprintln!("no strata profile found to roll back");
                        std::process::exit(1);
                    }
                    let ok = agentguard_core::tuning::rollback_strata(&profile, "127.0.0.1", 8280);
                    if ok { println!("strata profile rolled back to .agentguard-bak"); }
                    else { eprintln!("strata rollback failed"); std::process::exit(1); }
                    return;
                }
                let info = agentguard_core::tuning::detect_engine();
                let profile = info.config_path.clone().unwrap_or_default();
                if profile.is_empty() { eprintln!("no strata profile found"); std::process::exit(1); }
                let candidates = agentguard_core::params::candidates_for(&mode, "strata");
                let res = agentguard_core::tuning::tune_strata(&profile, "127.0.0.1", 8280, &info.model, &candidates, prompt_tokens, max_output, passes, apply);
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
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
                let res = agentguard_core::tuning::tune_ollama(&model, "127.0.0.1", 11434, &base, &candidates, passes);
                if let Some(svc) = &service {
                    eprintln!("restoring {svc}");
                    let _ = std::process::Command::new("sudo").args(["systemctl", "start", svc]).output();
                }
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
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
            let res = agentguard_core::tuning::tune_llama(&model, port, &base, &candidates, prompt_tokens, max_output, &gpu, passes);
            if let Some(svc) = &service {
                eprintln!("restoring service {svc}");
                let _ = std::process::Command::new("sudo").args(["systemctl", "start", svc]).output();
            }
            println!("{}", serde_json::to_string_pretty(&res).unwrap());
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
            println!("public key for verification: {}", signer.verifying_key().to_bytes().iter().map(|b| format!("{b:02x}")).collect::<String>());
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
    }
}
