use axum::{
    extract::Json,
    http::StatusCode,
    response::{Html, IntoResponse, Response},
    routing::{get, post},
    Router,
};
use tokio::net::TcpListener;

use agentguard_core::hardware;
use agentguard_providers::adapters::all_adapters;
use agentguard_core::http::{http_get, http_post_json};
use agentguard_providers::ProviderAdapter;

// Vendor public key (public by design; same key as CLI, embedded for offline validation).
const TRUSTED_LICENSE_KEY: &str = "e43db3df630c99f71124df582199078ea1f10770c81ef3e1e1d0b6c5aa381c09";

const INDEX: &str = include_str!("../assets/index.html");
const INFRA: &str = include_str!("../assets/infra.html");
const PROVIDERS: &str = include_str!("../assets/providers.html");
const MODELS: &str = include_str!("../assets/models.html");
const BENCHMARKS: &str = include_str!("../assets/benchmarks.html");
const KANBAN: &str = include_str!("../assets/kanban.html");
const OPTIMIZE: &str = include_str!("../assets/optimize.html");
const MONITOR: &str = include_str!("../assets/monitor.html");
const BACKUP: &str = include_str!("../assets/backup.html");
const SECURITY: &str = include_str!("../assets/security.html");
const LICENSE: &str = include_str!("../assets/license.html");
const UPDATES: &str = include_str!("../assets/updates.html");
const SETTINGS: &str = include_str!("../assets/settings.html");
const RELEASE_PREVIEW: &str = include_str!("../../../release/preview.html");
const STYLE: &str = include_str!("../assets/style.css");
const I18N: &str = include_str!("../assets/i18n.js");
const TUNING: &str = include_str!("../assets/tuning.html");

fn board_path() -> String {
    // Absoluter Pfad bevorzugt, dann relative Fallbacks
    if let Ok(p) = std::env::var("AGENTGUARD_KANBAN") {
        if std::path::Path::new(&p).exists() {
            return p;
        }
    }
    let candidates = [
        "/home/fenris/projects/agentguard/kanban/board.json",
        "kanban/board.json",
        "../kanban/board.json",
        "../../kanban/board.json",
    ];
    for candidate in &candidates {
        if std::path::Path::new(candidate).exists() {
            return candidate.to_string();
        }
    }
    candidates[0].to_string()
}

async fn health() -> &'static str {
    "ok"
}

async fn api_hardware() -> Json<hardware::HardwareInventory> {
    Json(hardware::scan())
}

async fn api_providers() -> Json<Vec<serde_json::Value>> {
    let mut out = Vec::new();
    for adapter in all_adapters() {
        let status = adapter.detect().unwrap_or_else(|e| agentguard_providers::ProviderStatus {
            name: adapter.name().to_string(),
            found: false,
            version: None,
            endpoint: None,
            detected_via: vec![format!("error: {e:?}")],
        });
        let health = adapter.health_check().unwrap_or_else(|e| agentguard_providers::HealthStatus {
            provider: adapter.name().to_string(),
            ok: false,
            latency_ms: None,
            details: format!("{e:?}"),
        });
        out.push(serde_json::json!({
            "name": adapter.name(),
            "status": status,
            "health": health,
            "capabilities": adapter.capabilities(),
        }));
    }
    Json(out)
}

#[derive(serde::Deserialize)]
struct BenchReq {
    host: String,
    port: u16,
    model: String,
    #[serde(default = "default_prompt")]
    prompt_tokens: usize,
    #[serde(default = "default_output")]
    max_output_tokens: usize,
}
fn default_prompt() -> usize { 512 }
fn default_output() -> usize { 128 }
fn default_stress() -> usize { 16384 }

fn db_path() -> String {
    std::env::var("AGENTGUARD_DB").unwrap_or_else(|_| "agentguard.db".into())
}

async fn api_calculate(Json(spec): Json<agentguard_core::calculator::ModelSpec>) -> Response {
    match agentguard_core::calculator::estimate_vram(&spec) {
        Ok(est) => Json(serde_json::to_value(est).unwrap()).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(serde_json::json!({"error": e}))).into_response(),
    }
}

async fn api_benchmarks() -> Response {
    match agentguard_core::history::init_history(&db_path()).await {
        Ok(pool) => Json(agentguard_core::history::fetch(&pool, 50).await.unwrap_or_default()).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({"error": e}))).into_response(),
    }
}

async fn api_benchmark_run(Json(req): Json<BenchReq>) -> Response {
    // Lizenz-Check: benchmark_engine ab Advanced
    let hb = TRUSTED_LICENSE_KEY;
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&hex_bytes(hb));
    let vk = match ed25519_dalek::VerifyingKey::from_bytes(&arr) {
        Ok(k) => k,
        Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({"error": "embedded vendor key invalid"}))).into_response(),
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    match agentguard_core::license::load_default_license(&vk, now) {
        Ok(l) if agentguard_core::license::feature_allowed(&l, "benchmark_engine") => {}
        _ => return (StatusCode::FORBIDDEN, Json(serde_json::json!({"error": "feature 'benchmark_engine' requires an Advanced license (79 EUR)"}))).into_response(),
    }

    let target = agentguard_core::benchmark::BenchmarkTarget {
        provider: "local".into(),
        host: req.host,
        port: req.port,
        path: "/v1/chat/completions".into(),
        model: req.model,
    };
    let prompt = req.prompt_tokens;
    let output = req.max_output_tokens;
    let db = db_path();
    let run = tokio::task::spawn_blocking(move || agentguard_core::benchmark::run_benchmark(&target, prompt, output, 120_000)).await;
    match run {
        Ok(Ok(run)) => {
            match agentguard_core::history::init_history(&db).await {
                Ok(pool) => {
                    if let Err(e) = agentguard_core::history::record(&pool, &run).await {
                        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({"error": e, "run": run}))).into_response();
                    }
                }
                Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({"error": e}))).into_response(),
            }
            Json(serde_json::to_value(&run).unwrap()).into_response()
        }
        Ok(Err(e)) => (StatusCode::BAD_GATEWAY, Json(serde_json::json!({"error": e}))).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({"error": format!("{e}")}))).into_response(),
    }
}

async fn api_export(format: String) -> Response {
    let hw = serde_json::to_value(agentguard_core::hardware::scan()).unwrap();
    let mut providers = Vec::new();
    for a in all_adapters() {
        providers.push(serde_json::json!({"name": a.name(), "status": a.detect().unwrap_or_else(|e| agentguard_providers::ProviderStatus { name: a.name().to_string(), found: false, version: None, endpoint: None, detected_via: vec![format!("error: {e:?}")] })}));
    }
    let benches = match agentguard_core::history::init_history(&db_path()).await {
        Ok(pool) => agentguard_core::history::fetch(&pool, 100).await.unwrap_or_default(),
        Err(_) => vec![],
    };
    match format.as_str() {
        "json" => {
            let body = agentguard_core::report::report_json(&hw, &providers, &benches);
            ([(axum::http::header::CONTENT_TYPE, "application/json")], body).into_response()
        }
        "html" => {
            let body = agentguard_core::report::report_html(&hw, &providers, &benches);
            ([(axum::http::header::CONTENT_TYPE, "text/html")], body).into_response()
        }
        _ => {
            let body = agentguard_core::report::report_markdown(&hw, &providers, &benches);
            ([(axum::http::header::CONTENT_TYPE, "text/markdown")], body).into_response()
        }
    }
}

async fn api_kanban() -> Response {
    match std::fs::read_to_string(board_path()) {
        Ok(text) => match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(board) => Json(board).into_response(),
            Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("invalid board json: {e}")).into_response(),
        },
        Err(e) => (StatusCode::NOT_FOUND, format!("kanban board not found: {e}")).into_response(),
    }
}


fn serve_file(path: &str, ctype: &str) -> Response {
    match std::fs::read(path) {
        Ok(bytes) => axum::response::Response::builder().header(axum::http::header::CONTENT_TYPE, ctype).body(axum::body::Body::from(bytes)).unwrap(),
        Err(_) => (StatusCode::NOT_FOUND, "file not found").into_response(),
    }
}

async fn api_recommendations() -> Response {
    let hw = tokio::task::spawn_blocking(agentguard_core::hardware::scan).await.unwrap();
    let pool = match agentguard_core::history::init_history(&db_path()).await {
        Ok(p) => Some(p),
        Err(_) => None,
    };
    let last_decode = match &pool {
        Some(p) => agentguard_core::history::latest_decode_tps(p).await.unwrap_or(None),
        None => None,
    };
    Json(agentguard_core::optimizer::analyze(&hw, last_decode)).into_response()
}

async fn api_rules() -> Response {
    let hw = tokio::task::spawn_blocking(agentguard_core::hardware::scan).await.unwrap();
    let providers = tokio::task::spawn_blocking(|| {
        agentguard_providers::adapters::all_adapters()
            .iter()
            .map(|a| (a.name().to_string(), if a.detect().map(|s| s.found).unwrap_or(false) { "running".to_string() } else { "not_found".to_string() }))
            .collect::<Vec<(String, String)>>()
    }).await.unwrap();
    let budget: f64 = std::env::var("AGENTGUARD_COST_BUDGET").ok().and_then(|v| v.parse().ok()).unwrap_or(100.0);
    Json(agentguard_core::rules::evaluate_all(&hw, &providers, 0.0, budget)).into_response()
}

fn transactions_file() -> String {
    // S3: gemeinsames Audit-Log für CLI und Server (Override: AGENTGUARD_TX,
    // sonst ~/.local/state/agentguard/transactions.json — CWD-unabhängig).
    agentguard_core::transaction::default_log_path()
}

async fn api_transactions() -> Json<serde_json::Value> {
    let text = std::fs::read_to_string(transactions_file()).unwrap_or_else(|_| "[]".into());
    Json(serde_json::from_str(&text).unwrap_or_else(|_| serde_json::json!([])))
}

async fn api_transactions_demo() -> Response {
    let cfg = "artifacts/test_config.json";
    let snap_dir = "artifacts/snapshots";
    std::fs::create_dir_all("artifacts").ok();
    std::fs::write(cfg, "{\"token_delay_ms\": 20}").unwrap();
    let mut tx = match agentguard_core::transaction::snapshot(cfg, snap_dir) {
        Ok(t) => t,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({"error": e}))).into_response(),
    };
    let target = agentguard_core::benchmark::BenchmarkTarget {
        provider: "mock".into(),
        host: "127.0.0.1".into(),
        port: std::env::var("AGENTGUARD_PORT").ok().and_then(|v| v.parse::<u16>().ok()).unwrap_or(8787),
        path: "/mock/chat".into(),
        model: "mock-model".into(),
    };
    let before = tokio::task::spawn_blocking({ let t = target.clone(); move || agentguard_core::benchmark::run_benchmark(&t, 100, 100, 60_000) }).await.unwrap();
    let before_tps = match &before { Ok(r) => r.decode_tps.unwrap_or(0.0), Err(_) => 0.0 };
    if let Err(e) = agentguard_core::transaction::apply_change(&mut tx, "{\"token_delay_ms\": 60}") {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({"error": e}))).into_response();
    }
    let after = tokio::task::spawn_blocking({ let t = target.clone(); move || agentguard_core::benchmark::run_benchmark(&t, 100, 100, 60_000) }).await.unwrap();
    let after_tps = match &after { Ok(r) => r.decode_tps.unwrap_or(0.0), Err(_) => 0.0 };
    let rolled = agentguard_core::transaction::verify_and_rollback(&mut tx, before_tps, after_tps, 0.2).unwrap_or(false);
    let restored = std::fs::read_to_string(cfg).unwrap_or_default();
    let mut list: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(transactions_file()).unwrap_or_else(|_| "[]".into())).unwrap_or_else(|_| vec![]);
    list.push(serde_json::to_value(&tx).unwrap());
    std::fs::write(transactions_file(), serde_json::to_string_pretty(&list).unwrap()).ok();
    Json(serde_json::json!({
        "transaction": tx,
        "before_decode_tps": before_tps,
        "after_decode_tps": after_tps,
        "rolled_back": rolled,
        "config_restored": restored.contains("20"),
    })).into_response()
}

async fn api_security() -> Json<Vec<serde_json::Value>> {
    let mut checks = Vec::new();
    checks.push(serde_json::json!({"name": "Hardware-Scan read-only", "pass": true, "detail": "scan() liest nur /proc, /sys und ruft nvidia-smi lesend auf; keine Schreibvorgänge"}));
    let sample = "token sk-SECRET1234567890 and Bearer abc1234567890";
    let scrubbed = agentguard_core::report::scrub_secrets(sample);
    checks.push(serde_json::json!({"name": "Secret-Maskierung", "pass": !scrubbed.contains("sk-SECRET") && !scrubbed.contains("Bearer abc"), "detail": "sk-/AIza/Bearer/JWT-Patterns werden ersetzt"}));
    let kanban = std::fs::read_to_string("kanban/board.json").unwrap_or_else(|_| "[]".into());
    let clean = !kanban.contains("sk-") && !kanban.contains("AIza") && !kanban.contains("Bearer ");
    checks.push(serde_json::json!({"name": "Kanban-Board ohne Secrets", "pass": clean, "detail": "board.json auf Secret-Patterns geprüft"}));
    checks.push(serde_json::json!({"name": "Server-Bindung", "pass": false, "detail": "bindet 0.0.0.0:8787 (LAN-exponiert) — für Produktion Tailscale/Reverse-Proxy empfohlen"}));
    checks.push(serde_json::json!({"name": "Update-Signatur", "pass": false, "detail": "Ed25519-signierte Updates sind Meilenstein M4 — noch nicht implementiert"}));
    Json(checks)
}

async fn api_license() -> Json<serde_json::Value> {
    let tiers: Vec<serde_json::Value> = ["starter", "basic", "advanced", "pro", "complete"].iter().map(|t| serde_json::json!({"name": t, "price_eur": agentguard_core::license::price_eur(t), "devices": agentguard_core::license::device_limit(t), "features": agentguard_core::license::features_for(t)})).collect();
    let hb = TRUSTED_LICENSE_KEY;
    let mut arr = [0u8; 32];
    let hb_bytes = hex_bytes(hb);
    arr.copy_from_slice(&hb_bytes);
    let vk = ed25519_dalek::VerifyingKey::from_bytes(&arr).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let active = match agentguard_core::license::load_default_license(&vk, now) {
        Ok(l) => serde_json::json!({"tier": l.license.tier, "features": agentguard_core::license::features_for(&l.license.tier), "expires_at": l.license.expires_at_epoch, "valid": true}),
        Err(_) => serde_json::json!({"tier": null, "features": [], "expires_at": null, "valid": false}),
    };
    Json(serde_json::json!({"tiers": tiers, "active": active}))
}

#[derive(serde::Deserialize)]
struct LicenseImportReq {
    license_json: String,
}

async fn api_license_import(Json(req): Json<LicenseImportReq>) -> Response {
    let hb = TRUSTED_LICENSE_KEY;
    let mut arr = [0u8; 32];
    let hb_bytes = hex_bytes(hb);
    arr.copy_from_slice(&hb_bytes);
    let vk = match ed25519_dalek::VerifyingKey::from_bytes(&arr) {
        Ok(k) => k,
        Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({"error": "embedded vendor key invalid"}))).into_response(),
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    match agentguard_core::license::import_license(&req.license_json, &vk, now) {
        Ok(signed) => {
            if let Err(e) = agentguard_core::license::save_license(&signed) {
                return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({"error": e}))).into_response();
            }
            Json(serde_json::json!({"status": "imported", "tier": signed.license.tier, "features": agentguard_core::license::features_for(&signed.license.tier)})).into_response()
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(serde_json::json!({"error": e}))).into_response(),
    }
}

fn hex_bytes(s: &str) -> Vec<u8> {
    s.as_bytes().chunks(2).filter_map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect()
}

async fn api_updates() -> Response {
    match agentguard_core::http::http_get("127.0.0.1", 8790, "/manifest/stable", 5000) {
        Ok(r) if r.status == 200 => match serde_json::from_str::<serde_json::Value>(&r.body) {
            Ok(v) => Json(v).into_response(),
            Err(e) => (StatusCode::BAD_GATEWAY, Json(serde_json::json!({"error": e.to_string()}))).into_response(),
        },
        _ => (StatusCode::SERVICE_UNAVAILABLE, Json(serde_json::json!({"error": "updater not running — start agentguard-updater"}))).into_response(),
    }
}

async fn api_settings() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "host": "0.0.0.0",
        "port": 8787,
        "db": db_path(),
        "cost_budget_eur": std::env::var("AGENTGUARD_COST_BUDGET").unwrap_or_else(|_| "100".into()),
        "update_url": std::env::var("AGENTGUARD_UPDATE_URL").unwrap_or_else(|_| "http://127.0.0.1:8790".into()),
        "scan_mode": "read-only",
        "telemetry": "none",
    }))
}

async fn mock_chat() -> Response {
    let delay_ms: u64 = std::fs::read_to_string("artifacts/test_config.json")
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("token_delay_ms").and_then(|d| d.as_u64()))
        .unwrap_or(20);
    let stream = futures::stream::unfold(0u64, move |i| async move {
        if i < 100 {
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
            let item: (Result<axum::body::Bytes, std::io::Error>, u64) = (Ok(axum::body::Bytes::from(format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"tok{} \"}}}}]}}\n\n", i))), i + 1);
            Some(item)
        } else {
            None
        }
    });
    Response::builder()
        .header("Content-Type", "text/event-stream")
        .body(axum::body::Body::from_stream(stream))
        .unwrap()
}

async fn api_engine() -> Response {
    Json(agentguard_core::tuning::detect_engine()).into_response()
}

#[derive(serde::Deserialize)]
struct TuneReq {
    model: String,
    port: u16,
    #[serde(default = "default_ctx")]
    ctx: usize,
    #[serde(default = "default_ngl")]
    ngl: u32,
    #[serde(default = "default_prompt")]
    prompt_tokens: usize,
    /// Wort-Budget für den validen Stress-Needle-Benchmark (Strata-Messung).
    #[serde(default = "default_stress")]
    stress_tokens: usize,
    #[serde(default = "default_output")]
    max_output: usize,
    #[serde(default = "default_mode")]
    mode: String,
    #[serde(default)]
    engine: String,
    #[serde(default)]
    apply: bool,
    #[serde(default)]
    rollback: bool,
    /// 1.2.1: KV-Trade-off (k8v4/q4_0) automatisch übernehmen, wenn Gates
    /// passen und echter Gewinn da ist. Default false → nur Vorschlag.
    #[serde(default)]
    allow_kv_tradeoff: bool,
    /// S3-Apply-Loop: Dienste, deren Neustart in diesem Lauf erlaubt ist
    /// (z. B. ["strata"]). Ohne Freigabe wird strata.service nicht gestartet/neugestartet.
    #[serde(default)]
    approve_restart: Vec<String>,
    /// F4: Feste Vorgaben, die immer gesetzt bleiben (Format "FLAG=***",
    /// z. B. ["--max-context=131072", "--kv=int8"]). Gepinnte Parameter
    /// werden nie geswept; unbekannte Flags lehnt die API mit 400 ab.
    #[serde(default)]
    pins: Vec<String>,
}
fn default_ctx() -> usize { 4096 }
fn default_ngl() -> u32 { 99 }
fn default_mode() -> String { "standard".into() }

async fn api_tune(Json(req): Json<TuneReq>) -> Response {
    // Lizenz-Check: auto_optimization ab Pro
    let hb = TRUSTED_LICENSE_KEY;
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&hex_bytes(hb));
    let vk = match ed25519_dalek::VerifyingKey::from_bytes(&arr) {
        Ok(k) => k,
        Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({"error": "embedded vendor key invalid"}))).into_response(),
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    match agentguard_core::license::load_default_license(&vk, now) {
        Ok(l) if agentguard_core::license::feature_allowed(&l, "auto_optimization") => {}
        _ => return (StatusCode::FORBIDDEN, Json(serde_json::json!({"error": "feature 'auto_optimization' requires a Pro license (129 EUR)"}))).into_response(),
    }

    let model = req.model.clone();
    let port = req.port;
    let ctx = req.ctx;
    let ngl = req.ngl;
    let pt = req.prompt_tokens;
    let st = req.stress_tokens;
    let mo = req.max_output;
    let mode = req.mode;
    let engine = req.engine;
    let apply = req.apply;
    let rollback = req.rollback;
    let allow_kv_tradeoff = req.allow_kv_tradeoff;
    let approve_restart = req.approve_restart.clone();
    let log_path = agentguard_core::transaction::default_log_path();
    // S3-Apply-Loop: strata.service (geschützte Unit) wird NUR nach expliziter
    // Freigabe (approve_restart) neu gestartet — auch nicht über die API.
    let pre_policy = agentguard_core::tuning::RestartPolicy::new(&approve_restart);
    let wants_strata = engine == "strata" || (engine.is_empty() && port == 8280);
    if wants_strata && !pre_policy.allows("strata.service") {
        return (StatusCode::FORBIDDEN, Json(serde_json::json!({ "error": pre_policy.denial("strata.service") }))).into_response();
    }
    // F4: Pins parsen (["--flag=***") — Formatprüfung VOR dem Lauf;
    // die Flag-Validierung gegen die Registry passiert tune_strata.
    let mut pins = std::collections::HashMap::new();
    for r in &req.pins {
        match r.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") && !value.is_empty() => {
                pins.insert(flag.to_string(), value.to_string());
            }
            _ => return (StatusCode::BAD_REQUEST, Json(serde_json::json!({"error": format!("pins-Eintrag '{r}' ungültig — Format: --flag=***")}))).into_response(),
        }
    }
    let handle = tokio::task::spawn_blocking(move || {
        let policy = agentguard_core::tuning::RestartPolicy::new(&approve_restart);
        if engine == "strata" || engine.is_empty() && port == 8280 {
            let info = agentguard_core::tuning::detect_engine();
            let profile = info.config_path.clone().unwrap_or_default();
            if profile.is_empty() {
                return serde_json::json!({"error": "no strata profile found"});
            }
            if rollback {
                return match agentguard_core::tuning::rollback_strata(&profile, "127.0.0.1", 8280, &policy) {
                    Ok(ok) => serde_json::json!({"rolled_back": ok}),
                    Err(e) => serde_json::json!({"error": e}),
                };
            }
            let candidates = agentguard_core::params::candidates_for(&mode, "strata");
            return match agentguard_core::tuning::tune_strata(&profile, "127.0.0.1", 8280, &info.model, &candidates, &pins, st, mo, 2, apply, allow_kv_tradeoff, &policy, Some(&log_path)) {
                Ok(res) => serde_json::to_value(&res).unwrap(),
                Err(e) => serde_json::json!({"error": e}),
            };
        }
        if engine == "ollama" {
            let pid = agentguard_core::tuning::running_llama_pid();
            let service = agentguard_core::tuning::service_for_pid(pid);
            if let Some(svc) = &service {
                let _ = std::process::Command::new("sudo").args(["systemctl", "stop", svc]).output();
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
            let model = if model.is_empty() { "qwen2.5:3b".to_string() } else { model.clone() };
            let mut base = std::collections::HashMap::new();
            base.insert("num_ctx".to_string(), ctx.to_string());
            let candidates = agentguard_core::params::candidates_for(&mode, "ollama");
            let res = agentguard_core::tuning::tune_ollama(&model, "127.0.0.1", 11434, &base, &candidates, 2, Some(&log_path));
            if let Some(svc) = &service {
                let _ = std::process::Command::new("sudo").args(["systemctl", "start", svc]).output();
            }
            return serde_json::to_value(&res).unwrap();
        }
        // llama.cpp (default)
        let engine_info = agentguard_core::tuning::detect_llama();
        let model = if model.is_empty() { engine_info.model.clone() } else { model.clone() };
        if model.is_empty() {
            return serde_json::json!({"error": "no running llama instance found"});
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
        let res = agentguard_core::tuning::tune_llama(&model, port, &base, &candidates, pt, mo, "1", 2, Some(&log_path));
        if let Some(svc) = &service {
            eprintln!("restoring service {svc}");
            let _ = std::process::Command::new("sudo").args(["systemctl", "start", svc]).output();
        }
        serde_json::to_value(&res).unwrap()
    }).await;
    match handle {
        Ok(res) => Json(res).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({"error": format!("{e}")}))).into_response(),
    }
}

// --- S1/S2/Doctor-Unterstützung: Katalog, Vergleich, Kosten, Drift (Wishlist #1/#4/#5/#6) ---

async fn api_catalog(axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>) -> Response {
    let hw = hardware::scan();
    let task = params.get("task").cloned();
    let ctx: usize = params.get("ctx").and_then(|v| v.parse().ok()).unwrap_or(8192);
    let quality = params.get("quality").cloned().unwrap_or_else(|| "balanced".into());
    let limit: usize = params.get("limit").and_then(|v| v.parse().ok()).unwrap_or(10);
    let fits = agentguard_core::catalog::rank_models(&hw, task.as_deref(), ctx, &quality, limit);
    let (_, budget_notes) = agentguard_core::catalog::vram_budget(&hw.gpus);
    Json(serde_json::json!({
        "hardware_vram_notes": budget_notes,
        "fits": fits,
        "engines": agentguard_core::catalog::engine_catalog(),
        "basis": agentguard_core::catalog::THEORETICAL,
    })).into_response()
}

async fn api_compare(axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>) -> Response {
    let info = agentguard_core::tuning::detect_engine();
    let hw = hardware::scan();
    let ctx: usize = params.get("ctx").and_then(|v| v.parse().ok()).unwrap_or(8192);
    let task = params.get("task").cloned();
    let fits = agentguard_core::catalog::rank_models(&hw, task.as_deref(), ctx, "balanced", 10);
    let current_entry = if info.model.is_empty() {
        None
    } else {
        agentguard_core::catalog::search(&info.model).first().cloned()
    };
    Json(serde_json::json!({
        "current": {
            "engine": info.engine,
            "service": info.service,
            "model": info.model,
            "host": info.host,
            "port": info.port,
            "config_path": info.config_path,
        },
        "current_catalog_entry": current_entry,
        "alternatives": fits,
        "engines": agentguard_core::catalog::engine_catalog(),
        "basis": agentguard_core::catalog::THEORETICAL,
    })).into_response()
}

async fn api_cost(axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>) -> Response {
    let mut profile = agentguard_core::cost::CostProfile::default();
    if let Some(v) = params.get("kwh").and_then(|x| x.parse().ok()) { profile.eur_per_kwh = v; }
    if let Some(v) = params.get("watts").and_then(|x| x.parse().ok()) { profile.watts_under_load = v; }
    if let Some(v) = params.get("hours").and_then(|x| x.parse().ok()) { profile.hours_per_day = v; }
    if let Some(v) = params.get("price").and_then(|x| x.parse().ok()) { profile.hardware_price_eur = v; }
    if let Some(v) = params.get("months").and_then(|x| x.parse().ok()) { profile.amortization_months = v; }
    let tps: Option<f64> = match params.get("tps").and_then(|x| x.parse().ok()) {
        Some(t) => Some(t),
        None => match agentguard_core::history::init_history(&db_path()).await {
            Ok(pool) => agentguard_core::history::latest_decode_tps(&pool).await.ok().flatten(),
            Err(_) => None,
        },
    };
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
        if let Some(cp) = params.get("cloud_price").and_then(|x| x.parse().ok()) {
            out["cloud_verdict"] = serde_json::to_value(agentguard_core::cost::compare_with_cloud(&profile, t, cp)).unwrap_or_default();
        }
    }
    Json(out).into_response()
}

async fn api_doctor(axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>) -> Response {
    let threshold: f64 = params.get("threshold").and_then(|x| x.parse().ok()).unwrap_or(15.0);
    let hw = hardware::scan();
    let mut alerts: Vec<serde_json::Value> = Vec::new();
    for a in agentguard_core::rules::check_memory(&hw) {
        alerts.push(serde_json::json!({"rule": a.rule, "severity": a.severity, "message": a.message, "value": a.value}));
    }
    for a in agentguard_core::rules::check_temperature() {
        alerts.push(serde_json::json!({"rule": a.rule, "severity": a.severity, "message": a.message, "value": a.value}));
    }
    let mut run_count = 0usize;
    match agentguard_core::history::init_history(&db_path()).await {
        Ok(pool) => {
            let runs = agentguard_core::history::fetch(&pool, 500).await.unwrap_or_default();
            run_count = runs.len();
            let mut samples: Vec<(String, i64, f64)> = Vec::new();
            for r in &runs {
                let key_model = r["model"].as_str().unwrap_or("unknown");
                let key_prov = r["provider"].as_str().unwrap_or("local");
                let ts = r["measured_at"].as_i64().unwrap_or(0);
                if let Some(v) = r["decode_tps"].as_f64() {
                    samples.push((format!("decode_tps:{key_prov}/{key_model}"), ts, v));
                }
                if let Some(v) = r["ttft_ms"].as_f64() {
                    samples.push((format!("ttft_ms:{key_prov}/{key_model}"), ts, v));
                }
            }
            for a in agentguard_core::rules::check_drift(&samples, threshold) {
                alerts.push(serde_json::json!({"rule": a.rule, "severity": a.severity, "message": a.message, "value": a.value}));
            }
        }
        Err(e) => alerts.push(serde_json::json!({"rule": "db", "severity": "info", "message": format!("Keine Historie verfügbar: {e}"), "value": "-"})),
    }
    Json(serde_json::json!({"threshold_pct": threshold, "runs_analyzed": run_count, "alerts": alerts})).into_response()
}

fn app() -> Router {
    Router::new()
        .route("/", get(|| async { Html(INDEX) }))
        .route("/infra", get(|| async { Html(INFRA) }))
        .route("/providers", get(|| async { Html(PROVIDERS) }))
        .route("/kanban", get(|| async { Html(KANBAN) }))
        .route("/models", get(|| async { Html(MODELS) }))
        .route("/optimize", get(|| async { Html(OPTIMIZE) }))
        .route("/tuning", get(|| async { Html(TUNING) }))
        .route("/monitor", get(|| async { Html(MONITOR) }))
        .route("/backup", get(|| async { Html(BACKUP) }))
        .route("/security", get(|| async { Html(SECURITY) }))
        .route("/license", get(|| async { Html(LICENSE) }))
        .route("/updates", get(|| async { Html(UPDATES) }))
        .route("/settings", get(|| async { Html(SETTINGS) }))
        .route("/mock/chat", post(mock_chat))
        .route("/api/recommendations", get(api_recommendations))
        .route("/api/rules", get(api_rules))
        .route("/api/transactions", get(api_transactions))
        .route("/api/transactions/demo", post(api_transactions_demo))
        .route("/api/security", get(api_security))
        .route("/api/license", get(api_license))
        .route("/api/license/import", post(api_license_import))
        .route("/api/updates", get(api_updates))
        .route("/api/settings", get(api_settings))
        .route("/api/catalog", get(api_catalog))
        .route("/api/compare", get(api_compare))
        .route("/api/cost", get(api_cost))
        .route("/api/doctor", get(api_doctor))
        .route("/benchmarks", get(|| async { Html(BENCHMARKS) }))
        .route("/api/calculate", post(api_calculate))
        .route("/api/benchmarks", get(api_benchmarks))
        .route("/api/benchmark/run", post(api_benchmark_run))
        .route("/api/engine", get(api_engine))
        .route("/api/tune", post(api_tune))
        .route("/api/export.json", get(|| api_export("json".into())))
        .route("/api/export.html", get(|| api_export("html".into())))
        .route("/api/export.md", get(|| api_export("markdown".into())))
        .route("/assets/style.css", get(|| async { ([(axum::http::header::CONTENT_TYPE, "text/css")], Html(STYLE)) }))
        .route("/assets/i18n.js", get(|| async { ([(axum::http::header::CONTENT_TYPE, "application/javascript")], Html(I18N)) }))
        .route("/favicon.ico", get(|| async {
            ([(axum::http::header::CONTENT_TYPE, "image/svg+xml")], "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'><rect width='32' height='32' rx='6' fill='#131a22'/><path d='M16 4 L26 10 L26 22 L16 28 L6 22 L6 10 Z' fill='none' stroke='#4ea1ff' stroke-width='2'/></svg>")
        }))
        .route("/release", get(|| async { Html(RELEASE_PREVIEW) }))
        .route("/shots/overview.png", get(|| async { serve_file("artifacts/overview.png", "image/png") }))
        .route("/shots/infra.png", get(|| async { serve_file("artifacts/infra.png", "image/png") }))
        .route("/shots/providers.png", get(|| async { serve_file("artifacts/providers.png", "image/png") }))
        .route("/shots/models.png", get(|| async { serve_file("artifacts/models.png", "image/png") }))
        .route("/shots/benchmarks.png", get(|| async { serve_file("artifacts/benchmarks.png", "image/png") }))
        .route("/shots/optimize.png", get(|| async { serve_file("artifacts/optimize.png", "image/png") }))
        .route("/shots/monitor.png", get(|| async { serve_file("artifacts/monitor.png", "image/png") }))
        .route("/shots/backup.png", get(|| async { serve_file("artifacts/backup.png", "image/png") }))
        .route("/shots/security.png", get(|| async { serve_file("artifacts/security.png", "image/png") }))
        .route("/shots/license.png", get(|| async { serve_file("artifacts/license.png", "image/png") }))
        .route("/download/agentguard-starter-1.0.2.tar.gz", get(|| async { serve_file("release/artifacts/agentguard-starter-1.0.2.tar.gz", "application/gzip") }))
        .route("/download/agentguard-basic-1.0.2.tar.gz", get(|| async { serve_file("release/artifacts/agentguard-basic-1.0.2.tar.gz", "application/gzip") }))
        .route("/download/agentguard-advanced-1.0.2.tar.gz", get(|| async { serve_file("release/artifacts/agentguard-advanced-1.0.2.tar.gz", "application/gzip") }))
        .route("/download/agentguard-pro-1.0.2.tar.gz", get(|| async { serve_file("release/artifacts/agentguard-pro-1.0.2.tar.gz", "application/gzip") }))
        .route("/download/agentguard-complete-1.0.2.tar.gz", get(|| async { serve_file("release/artifacts/agentguard-complete-1.0.2.tar.gz", "application/gzip") }))
        .route("/download/agentguard-1.0.2-amd64.deb", get(|| async { serve_file("release/artifacts/agentguard-1.0.2-amd64.deb", "application/vnd.debian.binary-package") }))
        .route("/download/SHA256SUMS", get(|| async { serve_file("release/artifacts/SHA256SUMS", "text/plain") }))
        .route("/download/manifest-stable.json", get(|| async { serve_file("release/artifacts/manifest-stable.json", "application/json") }))
        .route("/health", get(health))
        .route("/api/hardware", get(api_hardware))
        .route("/api/providers", get(api_providers))
        .route("/api/kanban", get(api_kanban))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let port: u16 = std::env::var("AGENTGUARD_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8787);
    let host = std::env::var("AGENTGUARD_HOST").unwrap_or_else(|_| "0.0.0.0".into());
    let addr = format!("{host}:{port}");
    println!("agentguard-server {} listening on {}", agentguard_core::VERSION, addr);
    axum::serve(TcpListener::bind(addr).await?, app()).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_assets_contain_expected_sections() {
        assert!(INDEX.contains("Overview") && INDEX.contains("/api/hardware"));
        assert!(INFRA.contains("Infrastructure"));
        assert!(PROVIDERS.contains("Providers"));
        assert!(KANBAN.contains("Kanban"));
        assert!(MODELS.contains("Model Calculator"));
        assert!(BENCHMARKS.contains("Benchmarks"));
        assert!(STYLE.contains("--bg"));
    }

    #[tokio::test]
    async fn api_endpoints_serve_real_data() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async {
            axum::serve(listener, app()).await.unwrap();
        });
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let hw = tokio::task::spawn_blocking(move || http_get("127.0.0.1", port, "/api/hardware", 10000)).await.unwrap().unwrap();
        assert_eq!(hw.status, 200);
        let parsed: serde_json::Value = serde_json::from_str(&hw.body).unwrap();
        assert!(parsed["cpu"]["cores"].as_u64().unwrap() >= 1);
        let prov = tokio::task::spawn_blocking(move || http_get("127.0.0.1", port, "/api/providers", 10000)).await.unwrap().unwrap();
        let prov_json: serde_json::Value = serde_json::from_str(&prov.body).unwrap();
        assert_eq!(prov_json.as_array().unwrap().len(), 5);
        let kan = tokio::task::spawn_blocking(move || http_get("127.0.0.1", port, "/api/kanban", 10000)).await.unwrap().unwrap();
        assert_eq!(kan.status, 200);
        let calc = tokio::task::spawn_blocking(move || http_post_json("127.0.0.1", port, "/api/calculate", "{\"name\":\"t\",\"params_b\":7,\"layers\":32,\"kv_heads\":32,\"head_dim\":128,\"quant\":\"q4\",\"context\":4096,\"moe\":false,\"active_params_b\":null,\"offload_layers\":0}", 10000)).await.unwrap().unwrap();
        assert_eq!(calc.status, 200);
        assert!(calc.body.contains("total_vram_mb"));
        let export = tokio::task::spawn_blocking(move || http_get("127.0.0.1", port, "/api/export.json", 10000)).await.unwrap().unwrap();
        assert_eq!(export.status, 200);
        assert!(export.body.contains("\"product\":\"AgentGuard\""));
        server.abort();
    }
}
