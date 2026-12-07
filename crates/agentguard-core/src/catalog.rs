//! Modell- & Engine-Katalog: kuratierte Wissensbasis für
//! - S1: Reverse-Fit ("Ich habe einen PC — was passt?")
//! - S2: Vergleich aktueller Stand vs. Alternativen (Engine × Modell × Quantisierung)
//! - Beratung: task-gerechte Engine-Empfehlungen
//!
//! WICHTIG: Alle Größen-/Performance-Werte sind THEORETISCHE Schätzwerte
//! (publishierte Architekturdaten + typische GGUF-Quant-Größen, Stand 2026-12).
//! Lokale Verifikation steht aus — jedes Ergebnis trägt basis="theoretical".
//! Gemessene Werte kommen ausschließlich aus der Benchmark-Engine.

use crate::hardware::{GpuInfo, HardwareInventory};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuantVariant {
    pub quant: String, // z.B. "q4_k_m"
    pub weight_gb: f64,
    pub quality: String, // high | good | medium | lossy
    pub note: String,
}

/// Engine-Support-Matrix pro Modell.
/// llama.cpp = universell (GGUF). ollama = Library-Tag (theoretisch, Stand 2026-12;
/// zieht dasselbe GGUF — kein Geschwindigkeits-Vorteil ggü. llama.cpp).
/// strata = experimentell, eigenes Format — nur als "testen" markiert, nie berechenbar.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct EngineSupport {
    pub llama_cpp: bool,
    pub ollama: Option<String>,
    pub strata: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelEntry {
    pub id: String,
    pub name: String,
    pub family: String,
    pub params_b: f64,
    #[serde(default)]
    pub active_params_b: Option<f64>, // MoE: aktive Parameter pro Token
    pub layers: usize,
    pub kv_heads: usize,
    pub head_dim: usize,
    pub native_ctx: usize,
    pub tasks: Vec<String>, // chat | coding | reasoning | documents | vision | translation | agent
    pub quants: Vec<QuantVariant>,
    pub notes: String,
    pub basis: String, // "theoretical"
    /// Engine-Support (llama.cpp/ollama/strata) —Tags theoretisch, s. EngineSupport
    #[serde(default)]
    pub engines: EngineSupport,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineEntry {
    pub id: String,
    pub name: String,
    pub strengths: Vec<String>,
    pub weaknesses: Vec<String>,
    pub best_for: Vec<String>,
}

pub const THEORETICAL: &str = "theoretical (publishierte Architekturdaten, lokale Verifikation steht aus)";

fn q(quant: &str, weight_gb: f64, quality: &str, note: &str) -> QuantVariant {
    QuantVariant { quant: quant.into(), weight_gb, quality: quality.into(), note: note.into() }
}

/// ollama-Library-Tags + Strata-Eignung. MoE-Modelle (active_params_b gesetzt)
/// sind Strata-Kandidaten (Expert-Offload ist Stratas Nische) — aber nur "testen".
fn engine_support(id: &str, active: Option<f64>) -> EngineSupport {
    let ollama = match id {
        "qwen3-1.7b" => Some("qwen3:1.7b"),
        "qwen3-4b" => Some("qwen3:4b"),
        "qwen3-8b" => Some("qwen3:8b"),
        "qwen3-14b" => Some("qwen3:14b"),
        "qwen3-32b" => Some("qwen3:32b"),
        "qwen3-30b-a3b" => Some("qwen3:30b-a3b"),
        "llama-3.2-3b" => Some("llama3.2:3b"),
        "llama-3.1-8b" => Some("llama3.1:8b"),
        "llama-3.3-70b" => Some("llama3.3:70b"),
        "llama-3.2-11b-vision" => Some("llama3.2-vision:11b"),
        "llama-4-scout" => Some("llama4:scout"),
        "gemma-3-4b" => Some("gemma3:4b"),
        "gemma-3-12b" => Some("gemma3:12b"),
        "gemma-3-27b" => Some("gemma3:27b"),
        "phi-4-mini" => Some("phi4:3.8b"),
        "phi-4" => Some("phi4:14b"),
        "qwen2.5-coder-7b" => Some("qwen2.5-coder:7b"),
        "qwen2.5-coder-14b" => Some("qwen2.5-coder:14b"),
        "deepseek-r1-distill-qwen-14b" => Some("deepseek-r1:14b"),
        "deepseek-r1-distill-llama-70b" => Some("deepseek-r1:70b"),
        "mistral-small-3-24b" => Some("mistral-small3:24b"),
        "gpt-oss-20b" => Some("gpt-oss:20b"),
        "gpt-oss-120b" => Some("gpt-oss:120b"),
        "qwq-32b" => Some("qwq:32b"),
        _ => None, // Vision-8B etc.: nicht sicher in Library → GGUF manuell
    };
    let strata = if active.is_some() {
        Some("experimentell — eigenes Format; MoE-Offload ist Stratas Nische (erst testen, nie berechenbar)".to_string())
    } else {
        None
    };
    EngineSupport { llama_cpp: true, ollama: ollama.map(|s| s.to_string()), strata }
}

fn m(
    id: &str, name: &str, family: &str, params_b: f64, active: Option<f64>,
    layers: usize, kv_heads: usize, head_dim: usize, native_ctx: usize,
    tasks: &[&str], quants: Vec<QuantVariant>, notes: &str,
) -> ModelEntry {
    ModelEntry {
        id: id.into(), name: name.into(), family: family.into(), params_b, active_params_b: active,
        layers, kv_heads, head_dim, native_ctx,
        tasks: tasks.iter().map(|s| s.to_string()).collect(),
        quants, notes: notes.into(), basis: THEORETICAL.into(),
        engines: engine_support(id, active),
    }
}

/// Kuratierter Modellkatalog (Stand 2026-12). Größen = typische GGUF-Dateigrößen.
pub fn model_catalog() -> Vec<ModelEntry> {
    vec![
        // --- Klein (--<= 4B): Einsteiger, CPU/iGPU-tauglich ---
        m("qwen3-1.7b", "Qwen3-1.7B", "Qwen3", 1.7, None, 28, 8, 128, 32768,
          &["chat", "translation"],
          vec![q("q4_k_m", 1.1, "good", "guter Kompromiss"), q("q8_0", 1.9, "high", "nahezu verlustfrei")],
          "Sehr schnell, auch auf CPU/iGPU nutzbar. Gutes multilinguales Basis-Modell."),
        m("llama-3.2-3b", "Llama 3.2 3B", "Llama", 3.0, None, 28, 8, 64, 131072,
          &["chat", "documents"],
          vec![q("q4_k_m", 2.0, "good", "Standard"), q("q8_0", 3.4, "high", "hohe Qualität")],
          "Vision-Variante (3B) separat verfügbar. Riesiges 128k-Fenster für die Größe."),
        m("gemma-3-4b", "Gemma 3 4B", "Gemma", 4.4, None, 34, 8, 256, 131072,
          &["chat", "documents", "vision"],
          vec![q("q4_k_m", 3.0, "good", "Standard"), q("q8_0", 5.2, "high", "hohe Qualität")],
          "Multimodal (Bild+Text), starkes 128k-Fenster. QAT-Varianten verfügbar."),
        m("qwen3-4b", "Qwen3-4B", "Qwen3", 4.0, None, 36, 8, 128, 32768,
          &["chat", "reasoning"],
          vec![q("q4_k_m", 2.5, "good", "Standard"), q("q8_0", 4.3, "high", "hohe Qualität")],
          "Hybrid-Thinking (Denk-Modus abschaltbar). Beste 'kleine Denker'-Option."),
        m("phi-4-mini", "Phi-4-mini (3.8B)", "Phi", 3.8, None, 32, 8, 128, 131072,
          &["chat", "documents"],
          vec![q("q4_k_m", 2.5, "good", "Standard")],
          "Microsoft-Modell mit starkem Dokumenten-/Textverständnis für die Größe."),

        // --- Mittel (7-15B): Der Sweet Spot für 8-16 GB VRAM ---
        m("qwen3-8b", "Qwen3-8B", "Qwen3", 8.0, None, 36, 8, 128, 40960,
          &["chat", "reasoning", "coding", "agent"],
          vec![q("q4_k_m", 5.0, "good", "Standard-Empfehlung"), q("q8_0", 8.6, "high", "24/7-Qualität")],
          "Hybrid-Thinking, sehr breiter Task-Abdeckung. Beste Allrounder-Klasse 2026."),
        m("llama-3.1-8b", "Llama 3.1 8B", "Llama", 8.0, None, 32, 8, 128, 131072,
          &["chat", "translation"],
          vec![q("q4_k_m", 4.9, "good", "Standard"), q("q8_0", 8.5, "high", "hohe Qualität")],
          "128k-Fenster, sehr etabliert, breite Tool-Kompatibilität."),
        m("gemma-3-12b", "Gemma 3 12B", "Gemma", 12.0, None, 48, 8, 256, 131072,
          &["chat", "documents", "vision"],
          vec![q("q4_k_m", 8.0, "good", "Standard"), q("q8_0", 13.5, "high", "hohe Qualität")],
          "Multimodal mit 128k-Fenster. Gute Dokumentenanalyse für 12-16 GB VRAM."),
        m("qwen2.5-coder-7b", "Qwen2.5-Coder 7B", "Qwen2.5", 7.0, None, 28, 4, 128, 32768,
          &["coding"],
          vec![q("q4_k_m", 4.7, "good", "Standard"), q("q8_0", 8.0, "high", "hohe Qualität")],
          "Spezialisiert auf Code: Completion, Repair, Repo-Kontext. Älter, aber bewährt."),
        m("qwen3-14b", "Qwen3-14B", "Qwen3", 14.0, None, 40, 8, 128, 40960,
          &["chat", "reasoning", "coding", "agent"],
          vec![q("q4_k_m", 9.0, "good", "Standard"), q("q8_0", 15.3, "high", "24/7-Qualität")],
          "Deutlich stärker als 8B-Klasse, läuft auf 12-16 GB VRAM in Q4. Thinking-Modus."),
        m("qwen2.5-coder-14b", "Qwen2.5-Coder 14B", "Qwen2.5", 14.0, None, 48, 8, 128, 32768,
          &["coding"],
          vec![q("q4_k_m", 8.8, "good", "Standard"), q("q8_0", 15.0, "high", "hohe Qualität")],
          "Starker reinen Code-Allrounder; für Agenten/Qwen3-14B oft die bessere Wahl."),
        m("deepseek-r1-distill-qwen-14b", "DeepSeek-R1-Distill-14B", "DeepSeek", 14.0, None, 48, 8, 128, 131072,
          &["reasoning"],
          vec![q("q4_k_m", 9.0, "good", "Standard")],
          "Explizites Reasoning-Training (Chain-of-Thought sichtbar). Langsam bei langen Denkketten."),
        m("phi-4", "Phi-4 (14B)", "Phi", 14.7, None, 40, 8, 128, 16384,
          &["chat", "reasoning", "documents"],
          vec![q("q4_k_m", 9.1, "good", "Standard")],
          "Stark in Mathe/Wissen/Dokumenten; kleineres Kontextfenster als Konkurrenten."),

        // --- Groß (24-32B): 20-24 GB VRAM oder MoE-Offload ---
        m("mistral-small-3-24b", "Mistral Small 3 (24B)", "Mistral", 24.0, None, 40, 8, 128, 131072,
          &["chat", "vision", "coding"],
          vec![q("q4_k_m", 14.0, "good", "Standard"), q("q8_0", 24.5, "high", "hohe Qualität")],
          "Schnell für seine Größe, vision-fähig (neuere Revisionen), 128k-Fenster."),
        m("gemma-3-27b", "Gemma 3 27B", "Gemma", 27.0, None, 62, 8, 256, 131072,
          &["chat", "documents", "vision"],
          vec![q("q4_k_m", 17.0, "good", "Standard"), q("q8_0", 29.0, "high", "hohe Qualität")],
          "Starkes multimodales Flaggschiff der Mittelklasse; hoher VRAM-Bedarf in Q8."),
        m("qwen3-32b", "Qwen3-32B", "Qwen3", 32.0, None, 64, 8, 128, 40960,
          &["chat", "reasoning", "coding", "agent"],
          vec![q("q4_k_m", 20.0, "good", "Standard"), q("q8_0", 34.0, "high", "hohe Qualität")],
          "Dense-Allrounder mit Thinking-Modus; nahtloser Übergang zu Qwen3-Next/30B-A3B wenn VRAM knapp."),
        m("qwq-32b", "QwQ-32B", "Qwen3", 32.0, None, 64, 8, 128, 40960,
          &["reasoning"],
          vec![q("q4_k_m", 19.8, "good", "Standard")],
          "Reines Reasoning-Modell (Vorgänger von Qwen3-32B thinking). Nischig heute."),

        // --- MoE: active << total — schnell UND groß (Consumer-Highlight) ---
        m("qwen3-30b-a3b", "Qwen3-30B-A3B", "Qwen3-MoE", 30.5, Some(3.3), 48, 4, 128, 40960,
          &["chat", "reasoning", "agent"],
          vec![q("q4_k_m", 18.6, "good", "Standard"), q("q8_0", 32.0, "high", "hohe Qualität")],
          "30.5B Gesamt, nur 3.3B aktiv → Decoding schnell wie ein 3B-Modell. Thinking-Modus. Braucht aber ~19 GB für die Gewichte (Offload-fähig)."),
        m("gpt-oss-20b", "gpt-oss-20b", "OpenAI-OSS", 21.0, Some(3.6), 24, 8, 128, 131072,
          &["chat", "reasoning", "agent"],
          vec![q("mxfp4", 12.5, "good", "einzige offizielle Quantisierung")],
          "MXFP4-MoE, nur ~12.5 GB — passt auf 16-GB-Karten. Starke Tool-Use-Fähigkeit, 128k-Fenster."),
        m("gpt-oss-120b", "gpt-oss-120b", "OpenAI-OSS", 117.0, Some(5.1), 36, 8, 128, 131072,
          &["chat", "reasoning", "coding", "agent"],
          vec![q("mxfp4", 62.0, "good", "einzige offizielle Quantisierung")],
          "Riesiges MoE mit nur 5.1B aktiv. Braucht 80+ GB (Datenzentrum-GPU oder große Uni-Memory-Konstellationen)."),
        m("llama-4-scout", "Llama 4 Scout", "Llama-4", 109.0, Some(17.0), 48, 8, 128, 1048576,
          &["chat", "documents", "reasoning", "vision"],
          vec![q("mxfp4", 60.0, "good", "einzig übliche Quantisierung")],
          "1M-Token-Fenster, multimodales MoE. Braucht 64+ GB VRAM; auf Consumer-Hardware nur mit viel Offload (langsam)."),

        // --- 70B-Klasse: nur für 48+ GB / Multi-GPU / starker Offload ---
        m("llama-3.3-70b", "Llama 3.3 70B", "Llama", 70.6, None, 80, 8, 128, 131072,
          &["chat", "reasoning", "coding"],
          vec![q("q4_k_m", 40.2, "good", "Standard"), q("q8_0", 70.0, "high", "hohe Qualität")],
          "70B-Qualität auf Basis von 8B-Architektur. Q4 passt auf 48 GB; auf 24 GB nur mit CPU-Offload (deutlich langsamer)."),
        m("deepseek-r1-distill-llama-70b", "DeepSeek-R1-Distill-70B", "DeepSeek", 70.6, None, 80, 8, 128, 131072,
          &["reasoning"],
          vec![q("q4_k_m", 42.0, "good", "Standard")],
          "Stärkstes offenes Reasoning-Distillat. Sehr VRAM-hungrig; Meist nur mit Q3/Q2 oder starkem Offload praktikabel."),

        // --- Vision-Spezialisten ---
        m("qwen3-vl-8b", "Qwen3-VL 8B", "Qwen3-VL", 8.0, None, 36, 8, 128, 262144,
          &["vision", "documents", "chat"],
          vec![q("q4_k_m", 5.5, "good", "Standard")],
          "Visuelles Reasoning + OCR + GUI-Verständnis; 256k-Fenster. Beste kleine Vision-Option 2026."),
        m("llama-3.2-11b-vision", "Llama 3.2 11B Vision", "Llama", 11.0, None, 40, 8, 64, 131072,
          &["vision", "documents"],
          vec![q("q4_k_m", 7.1, "good", "Standard")],
          "Bildbeschreibung + Dokumenten-QA; solider Allrounder, Vision weniger stark als Qwen3-VL."),
    ]
}

/// Engine-Katalog: Laufzeit-Softwarelokum für lokale LLMs.
pub fn engine_catalog() -> Vec<EngineEntry> {
    vec![
        EngineEntry {
            id: "ollama".into(), name: "Ollama".into(),
            strengths: vec!["Einfachste Installation (1 Befehl)".into(), "Modell-Pulling mit 1 Zeile".into(), "OpenAI-kompatible API".into(), "Auto-GPU-Erkennung".into()],
            weaknesses: vec!["Feature-Updates hinterher hinkend".into(), "Weniger Feintuning-Parameter".into()],
            best_for: vec!["Einsteiger".into(), "Erste Schritte".into(), "Schnelle Experimente".into()],
        },
        EngineEntry {
            id: "llama.cpp".into(), name: "llama.cpp".into(),
            strengths: vec!["GGUF-Universalmittel".into(), "Maximale Hardware-Tauglichkeit (CPU/iGPU/Hybrid)".into(), "Flexibelster Layer-Offload".into(), "Neueste Modelle als Erste".into()],
            weaknesses: vec!["Manuelle Einrichtung".into(), "Viele Kommandozeilen-Parameter".into()],
            best_for: vec!["Enthusiasten".into(), "Maximale Flexibilität".into(), "CPU/Hybrid-Betrieb".into()],
        },
        EngineEntry {
            id: "lm-studio".into(), name: "LM Studio".into(),
            strengths: vec!["Desktop-GUI".into(), "Automatischer Modell-Download".into(), "Eingebaute Chat-Oberfläche".into()],
            weaknesses: vec!["Headless-Betrieb eingeschränkt".into(), "Tuning nur über UI".into()],
            best_for: vec!["Einsteiger".into(), "Desktop-Nutzer".into()],
        },
        EngineEntry {
            id: "vllm".into(), name: "vLLM".into(),
            strengths: vec!["Höchster Serving-Durchsatz".into(), "PagedAttention + Batchinging".into(), "OpenAI-API-Server".into()],
            weaknesses: vec!["Datacenter-GPUs vorausgesetzt".into(), "Keine Consumer-Quantisierungen".into(), "Hoher VRAM-Grundverbrauch".into()],
            best_for: vec!["API-Server".into(), "Mehrbenutzer-Betrieb".into()],
        },
        EngineEntry {
            id: "strata".into(), name: "Strata".into(),
            strengths: vec!["MoE-Expert-Offload".into(), "Multi-GPU-Layer-Split".into(), "Custom-Quantisierungen".into()],
            weaknesses: vec!["Jung, enges Ökosystem".into()],
            best_for: vec!["MoE auf Consumer-Hardware".into(), "Multi-GPU-Konstellationen".into()],
        },
    ]
}

pub fn by_id(id: &str) -> Option<ModelEntry> {
    model_catalog().into_iter().find(|m| m.id == id)
}

/// Sucht Katalogeinträge per Namens-Teilter (für "aktueller Stand" in compare).
pub fn search(query: &str) -> Vec<ModelEntry> {
    let q = query.to_lowercase();
    model_catalog().into_iter()
        .filter(|m| m.name.to_lowercase().contains(&q) || m.id.contains(&q) || m.family.to_lowercase().contains(&q))
        .collect()
}

#[derive(Debug, Clone, Serialize)]
pub struct FitResult {
    pub model: String,
    pub model_id: String,
    pub family: String,
    pub quant: String,
    pub quality: String,
    pub weight_gb: f64,
    pub kv_gb: f64,
    pub total_gb: f64,
    pub budget_gb: f64,
    pub fits_gpu: bool,
    pub fits_offload: bool, // Gewichte passen ins RAM, GPU nicht ganz
    pub task_match: bool,
    pub score: f64, // 0..100
    pub moe: bool,
    pub basis: String,
    pub engines: EngineSupport,
    pub notes: Vec<String>,
}

/// VRAM-Budget: größte einzelne GPU. Multi-GPU wird als Hinweis ausgegeben,
/// da Pooling engine-abhängig ist (llama.cpp: Layer-Split möglich).
pub fn vram_budget(gpus: &[GpuInfo]) -> (f64, Vec<String>) {
    let mut notes = Vec::new();
    let with_vram: Vec<&GpuInfo> = gpus.iter().filter(|g| g.vram_mb.unwrap_or(0) > 0).collect();
    if with_vram.is_empty() {
        notes.push("Keine GPU mit VRAM erkannt — nur CPU-Inferenz (langsam, kleine Modelle).".into());
        return (0.0, notes);
    }
    if with_vram.len() > 1 {
        notes.push(format!("{} GPUs erkannt — Pooling ist engine-abhängig; Fit-Berechnung nutzt die größte Karte.", with_vram.len()));
    }
    let best = with_vram.iter().map(|g| g.vram_mb.unwrap_or(0)).max().unwrap_or(0);
    (best as f64 / 1024.0, notes)
}

/// KV-Cache-Schätzung in GB (gleiche Formel wie calculator.rs, in GB).
fn kv_gb(layers: usize, kv_heads: usize, head_dim: usize, ctx: usize) -> f64 {
    (2.0 * layers as f64 * kv_heads as f64 * head_dim as f64 * ctx as f64 * 2.0) / 1e9
}

/// Fit-Score: Task-Match + VRAM-Fit + Qualitätspräferenz + MoE-Bonus + Headroom + Kontext.
fn score_fit(
    task_match: bool, fits_gpu: bool, fits_offload: bool,
    quality: &str, quality_pref: &str, moe: bool,
    weight_gb: f64, budget_gb: f64, ctx_ok: bool,
) -> f64 {
    let mut s = 0.0;
    if task_match { s += 40.0; }
    if fits_gpu { s += 30.0; } else if fits_offload { s += 5.0; }
    match quality_pref {
        "high" => { if quality == "high" { s += 20.0; } else if quality == "good" { s += 10.0; } }
        "speed" => { if weight_gb <= budget_gb * 0.5 { s += 20.0; } else { s += 5.0; } }
        _ => { if quality == "good" || quality == "high" { s += 15.0; } }
    }
    if moe { s += 10.0; }
    if fits_gpu && budget_gb > 0.0 {
        let headroom = ((budget_gb - weight_gb) / budget_gb).clamp(0.0, 1.0);
        s += headroom * 10.0;
    }
    if ctx_ok { s += 10.0; } else { s -= 10.0; }
    s
}

/// Reverse-Kalkulation: Hardware + Task + Kontext + Qualitätspräferenz
/// -> nach Score sortierte Fit-Ergebnisse (bestes Quant pro Modell).
pub fn rank_models(
    hw: &HardwareInventory, task: Option<&str>, ctx: usize,
    quality_pref: &str, limit: usize,
) -> Vec<FitResult> {
    let (budget_gb, budget_notes) = vram_budget(&hw.gpus);
    let ram_gb = hw.ram.available_mb as f64 / 1024.0;
    let mut results: Vec<FitResult> = Vec::new();

    for model in model_catalog() {
        let mut best: Option<FitResult> = None;
        for qv in &model.quants {
            let kv = kv_gb(model.layers, model.kv_heads, model.head_dim, ctx);
            let total = qv.weight_gb + kv + 1.0; // 1 GB Runtime-Overhead
            let fits_gpu = budget_gb > 0.0 && total <= budget_gb;
            let fits_offload = !fits_gpu && qv.weight_gb + kv <= ram_gb * 0.7;
            if !fits_gpu && !fits_offload { continue; }
            let task_match = match task {
                Some(t) => model.tasks.iter().any(|x| x == t),
                None => true,
            };
            let ctx_ok = model.native_ctx >= ctx;
            let score = score_fit(task_match, fits_gpu, fits_offload, &qv.quality, quality_pref, model.active_params_b.is_some(), qv.weight_gb, budget_gb, ctx_ok);
            let mut notes = budget_notes.clone();
            if fits_offload {
                notes.push("Passt nicht vollständig auf die GPU — CPU-Offload nötig (langsamer).".into());
            }
            if let Some(active) = model.active_params_b {
                notes.push(format!("MoE: {}B aktiv von {}B gesamt → schnelle Decodes.", active, model.params_b));
            }
            if !ctx_ok {
                notes.push(format!("Angefragtes Fenster {} > natives {} — YaRN/Scaling nötig.", ctx, model.native_ctx));
            }
            let fr = FitResult {
                model: model.name.clone(), model_id: model.id.clone(), family: model.family.clone(),
                quant: qv.quant.clone(), quality: qv.quality.clone(),
                weight_gb: qv.weight_gb, kv_gb: kv, total_gb: total, budget_gb,
                fits_gpu, fits_offload, task_match, score,
                moe: model.active_params_b.is_some(),
                basis: model.basis.clone(),
                engines: model.engines.clone(),
                notes,
            };
            let better = match &best {
                None => true,
                Some(b) => fr.score > b.score,
            };
            if better { best = Some(fr); }
        }
        if let Some(b) = best { results.push(b); }
    }

    results.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    results.truncate(limit);
    results
}

/// Engine-Empfehlung aus Hardware + Task. Liefert (primaere, alternativen, begruendungen).
pub fn recommend_engine(hw: &HardwareInventory, task: Option<&str>, moe_wunsch: bool) -> (String, Vec<String>, Vec<String>) {
    let gpu = hw.gpus.iter().any(|g| g.vram_mb.unwrap_or(0) > 0);
    let vram = hw.gpus.iter().filter_map(|g| g.vram_mb).max().unwrap_or(0);
    let mut reasons = Vec::new();
    if !gpu {
        reasons.push("Keine GPU erkannt → CPU-taugliche Engines: Ollama oder llama.cpp (kleine Modelle, Q4).".to_string());
        return ("ollama".into(), vec!["llama.cpp".into(), "lm-studio".into()], reasons);
    }
    reasons.push(format!("GPU mit {} MB VRAM erkannt.", vram));
    if let Some(t) = task {
        if t == "vision" {
            reasons.push("Vision-Task → Engine mit Multimodal-Support nötig: llama.cpp (mmproj) oder ollama (Vision-Modelle); Strata nutzt eigenes Vision-Setup.".to_string());
        }
    }
    if moe_wunsch {
        reasons.push("MoE-Wunsch → Strata (Expert-Offload) oder llama.cpp mit GGUF-MoE; gpt-oss-20b/Qwen3-30B-A3B passen ab ~16-20 GB.".to_string());
        if vram >= 16000 { return ("strata".into(), vec!["llama.cpp".into(), "ollama".into()], reasons); }
        return ("llama.cpp".into(), vec!["ollama".into(), "strata".into()], reasons);
    }
    if vram >= 24000 {
        reasons.push("Große Karte → llama.cpp (volle Flexibilität) oder vLLM (wenn Serving-Multi-User).".to_string());
        return ("llama.cpp".into(), vec!["vllm".into(), "ollama".into()], reasons);
    }
    reasons.push("Mittelklasse-GPU → llama.cpp/ollama; Einsteiger starten am schnellsten mit ollama.".to_string());
    ("llama.cpp".into(), vec!["ollama".into(), "lm-studio".into()], reasons)
}

/// Kuratierte GPU-Referenztabelle (Stand 2026-12, 2019–2026): ~45 SKUs statt
/// Voll-DB — deckt ab, was Nutzer real in LLM-Rechnern hat (Scan-Namen matchen die Aliase).
/// bw_gbs = publishierte Speicherbandbreite (theoretische Referenz, wie der ganze Katalog);
/// tier = relative Inferenzklasse 1–5.
#[derive(Debug, Clone, Serialize)]
pub struct GpuPerf {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub vram_mb: u64,
    pub tier: u8,
    pub bw_gbs: u16,
    pub note: &'static str,
}

const GPU_PERF: &[GpuPerf] = &[
    // --- Turing (2019, noch verbreitet) ---
    GpuPerf { name: "GTX 1080 Ti", aliases: &["1080 ti", "1080ti"], vram_mb: 11264, tier: 2, bw_gbs: 484, note: "Pascal, keine TensorCores — llama.cpp OK, ollama nur per GGUF" },
    GpuPerf { name: "RTX 2060", aliases: &["2060"], vram_mb: 6144, tier: 2, bw_gbs: 336, note: "Einstieg 2019 — für ≤7B Q4 brauchbar" },
    GpuPerf { name: "RTX 2060 Super/12GB", aliases: &["2060 super", "2060 12"], vram_mb: 8192, tier: 2, bw_gbs: 448, note: "" },
    GpuPerf { name: "RTX 2070", aliases: &["2070"], vram_mb: 8192, tier: 2, bw_gbs: 448, note: "" },
    GpuPerf { name: "RTX 2080 Ti", aliases: &["2080 ti", "2080ti"], vram_mb: 11264, tier: 3, bw_gbs: 616, note: "11 GB — Budget-Option für 13B Q4" },
    // --- Ampere (2020–2022) ---
    GpuPerf { name: "RTX 3060", aliases: &["3060"], vram_mb: 12288, tier: 2, bw_gbs: 360, note: "8- und 12-GB-Varianten; die 12er ist die KI-relevante" },
    GpuPerf { name: "RTX 3060 Ti", aliases: &["3060 ti", "3060ti"], vram_mb: 8192, tier: 2, bw_gbs: 448, note: "" },
    GpuPerf { name: "RTX 3070 Ti", aliases: &["3070 ti", "3070ti"], vram_mb: 8192, tier: 3, bw_gbs: 608, note: "" },
    GpuPerf { name: "RTX 3070", aliases: &["3070"], vram_mb: 8192, tier: 2, bw_gbs: 448, note: "" },
    GpuPerf { name: "RTX 3080 12GB", aliases: &["3080 12"], vram_mb: 12288, tier: 3, bw_gbs: 912, note: "" },
    GpuPerf { name: "RTX 3080 Ti", aliases: &["3080 ti", "3080ti"], vram_mb: 12288, tier: 3, bw_gbs: 912, note: "" },
    GpuPerf { name: "RTX 3080", aliases: &["3080"], vram_mb: 10240, tier: 3, bw_gbs: 760, note: "10-GB-Klassiker; 12-GB-Variante separat" },
    GpuPerf { name: "RTX 3090 Ti", aliases: &["3090 ti", "3090ti"], vram_mb: 24576, tier: 4, bw_gbs: 1008, note: "" },
    GpuPerf { name: "RTX 3090", aliases: &["3090"], vram_mb: 24576, tier: 4, bw_gbs: 936, note: "24 GB — beliebt für 30B+ Q4 und Layer-Split" },
    GpuPerf { name: "RTX A4000", aliases: &["a4000"], vram_mb: 16384, tier: 3, bw_gbs: 448, note: "Profi, Single-Slot" },
    GpuPerf { name: "RTX A5000", aliases: &["a5000"], vram_mb: 24576, tier: 4, bw_gbs: 768, note: "" },
    GpuPerf { name: "RTX A6000", aliases: &["a6000"], vram_mb: 49152, tier: 5, bw_gbs: 768, note: "48 GB Profi" },
    GpuPerf { name: "Tesla P40", aliases: &["p40"], vram_mb: 24576, tier: 2, bw_gbs: 347, note: "Pascal, keine TensorCores — Budget-24GB" },
    // --- Ada / RTX 40 (2022–2023) ---
    GpuPerf { name: "RTX 4060 Ti 16GB", aliases: &["4060 ti 16", "4060 16"], vram_mb: 16384, tier: 2, bw_gbs: 288, note: "16 GB, aber schmaler Bus" },
    GpuPerf { name: "RTX 4060 Ti", aliases: &["4060 ti", "4060ti"], vram_mb: 8192, tier: 2, bw_gbs: 288, note: "" },
    GpuPerf { name: "RTX 4060", aliases: &["4060"], vram_mb: 8192, tier: 2, bw_gbs: 272, note: "" },
    GpuPerf { name: "RTX 4070 Ti Super", aliases: &["4070 ti super", "4070ti super"], vram_mb: 16384, tier: 4, bw_gbs: 672, note: "" },
    GpuPerf { name: "RTX 4070 Ti", aliases: &["4070 ti", "4070ti"], vram_mb: 12288, tier: 3, bw_gbs: 504, note: "" },
    GpuPerf { name: "RTX 4070 Super", aliases: &["4070 super", "4070super"], vram_mb: 12288, tier: 3, bw_gbs: 504, note: "" },
    GpuPerf { name: "RTX 4070", aliases: &["4070"], vram_mb: 12288, tier: 3, bw_gbs: 504, note: "" },
    GpuPerf { name: "RTX 4080 Super", aliases: &["4080 super", "4080super"], vram_mb: 16384, tier: 4, bw_gbs: 736, note: "" },
    GpuPerf { name: "RTX 4080", aliases: &["4080"], vram_mb: 16384, tier: 4, bw_gbs: 717, note: "" },
    GpuPerf { name: "RTX 4090", aliases: &["4090"], vram_mb: 24576, tier: 5, bw_gbs: 1008, note: "Consumer-Flaggschiff 2022, 24 GB" },
    // --- Blackwell / RTX 50 (2025–2026) ---
    GpuPerf { name: "RTX 5060 Ti 16GB", aliases: &["5060 ti", "5060ti"], vram_mb: 16384, tier: 3, bw_gbs: 448, note: "16 GB Einstieg" },
    GpuPerf { name: "RTX 5070 Ti", aliases: &["5070 ti", "5070ti"], vram_mb: 16384, tier: 4, bw_gbs: 896, note: "" },
    GpuPerf { name: "RTX 5070", aliases: &["5070"], vram_mb: 12288, tier: 4, bw_gbs: 672, note: "" },
    GpuPerf { name: "RTX 5080", aliases: &["5080"], vram_mb: 16384, tier: 5, bw_gbs: 960, note: "" },
    GpuPerf { name: "RTX 5090", aliases: &["5090"], vram_mb: 32768, tier: 5, bw_gbs: 1792, note: "32 GB, schnellste Consumer-Karte" },
    // --- AMD (Vulkan/ROCm; llama.cpp läuft, ollama mit ROCm-Builds) ---
    GpuPerf { name: "RX 6700 XT", aliases: &["6700 xt", "6700xt"], vram_mb: 12288, tier: 2, bw_gbs: 384, note: "Vulkan/ROCm — Support varies" },
    GpuPerf { name: "RX 6800 XT", aliases: &["6800 xt", "6800xt"], vram_mb: 16384, tier: 3, bw_gbs: 576, note: "" },
    GpuPerf { name: "RX 6800", aliases: &["6800"], vram_mb: 16384, tier: 3, bw_gbs: 512, note: "" },
    GpuPerf { name: "RX 7800 XT", aliases: &["7800 xt", "7800xt"], vram_mb: 16384, tier: 3, bw_gbs: 624, note: "" },
    GpuPerf { name: "RX 7900 XTX", aliases: &["7900 xtx"], vram_mb: 24576, tier: 4, bw_gbs: 960, note: "24 GB AMD-Topmodell (RDNA3)" },
    GpuPerf { name: "RX 9070 XT", aliases: &["9070"], vram_mb: 16384, tier: 3, bw_gbs: 640, note: "RDNA4, ROCm-Vollsupport seit 2025" },
    // --- Intel (IPEX-LLM/Synapse — Beta-Charakter) ---
    GpuPerf { name: "Arc A770", aliases: &["a770"], vram_mb: 16384, tier: 3, bw_gbs: 560, note: "IPEX-LLM/Synapse — Beta" },
    GpuPerf { name: "Arc A750", aliases: &["a750"], vram_mb: 8192, tier: 2, bw_gbs: 512, note: "" },
    GpuPerf { name: "Arc B580", aliases: &["b580"], vram_mb: 12288, tier: 3, bw_gbs: 456, note: "Battlemage — Beta-Support" },
    // --- Apple Silicon (Unified Memory; Linux-Scan erkennt das NICHT — Referenzdaten) ---
    GpuPerf { name: "Apple M3 Max", aliases: &["m3 max"], vram_mb: 0, tier: 5, bw_gbs: 400, note: "Unified Memory (geteilt mit CPU)" },
    GpuPerf { name: "Apple M4 Pro", aliases: &["m4 pro"], vram_mb: 0, tier: 4, bw_gbs: 273, note: "Unified Memory" },
    GpuPerf { name: "Apple M4 Max", aliases: &["m4 max"], vram_mb: 0, tier: 5, bw_gbs: 546, note: "Unified Memory" },
    GpuPerf { name: "Apple M3 Ultra", aliases: &["m3 ultra"], vram_mb: 0, tier: 5, bw_gbs: 811, note: "Unified Memory, bis zu 512 GB" },
];

pub fn gpu_perf_table() -> &'static [GpuPerf] {
    GPU_PERF
}

/// Name → Referenztabelle (Fuzzy-Substring; längster Alias gewinnt:
/// "RTX 3080 Ti" trifft "3080 ti", nicht "3080").
pub fn lookup_gpu_perf(name: &str) -> Option<&'static GpuPerf> {
    let n = name.to_lowercase();
    let mut best: Option<(&'static GpuPerf, usize)> = None;
    for g in GPU_PERF {
        for a in g.aliases {
            if n.contains(a) {
                if best.map(|(_, l)| a.len() > l).unwrap_or(true) {
                    best = Some((g, a.len()));
                }
            }
        }
    }
    best.map(|(g, _)| g)
}

/// Theoretische Decode-Spanne (tok/s) für ein GGUF dieser Gewichtsgröße auf dieser GPU.
/// Auslastungsmodell (Referenz, keine Messung):
/// - große Modelle (≥4 GB): bandbreitengebunden, ~45–75 % der Spitzenbandbreite nutzbar
/// - kleine Modelle (≤2 GB): overhead-gebunden (Kernel-Launches), nur ~15–35 %
/// - dazwischen linear interpoliert
/// NUR Referenz — gemessen wird ausschließlich mit `agentguard bench`.
pub fn est_decode_tps(g: &GpuPerf, weight_gb: f64) -> Option<(f64, f64)> {
    if weight_gb <= 0.0 || g.bw_gbs == 0 {
        return None;
    }
    let t = ((weight_gb - 2.0) / 2.0).clamp(0.0, 1.0);
    let lo_util = 0.15 + 0.30 * t;
    let hi_util = 0.35 + 0.40 * t;
    let bw = g.bw_gbs as f64;
    Some((bw * lo_util / weight_gb, bw * hi_util / weight_gb))
}

/// Eine-Zeilen-GPU-Zusammenfassung für Konsolen-Ausgaben (Wizard):
/// Name + VRAM + PCIe-Link + Katalog-Tier + optionaler Decode-Hint.
pub fn gpu_line(g: &GpuInfo, hint_weight_gb: Option<f64>) -> String {
    let vram = g.vram_mb.map(|v| v.to_string()).unwrap_or_else(|| "?".into());
    let mut s = format!("{} — {} MB VRAM", g.name, vram);
    if let (Some(gen), Some(w)) = (g.pcie_gen_max, g.pcie_width) {
        if let Some(bw) = crate::hardware::pcie_bw_gbs(Some(gen), Some(w)) {
            s += &format!(" — PCIe {} x{} (~{:.1} GB/s)", gen, w, bw);
        }
    }
    if let Some(p) = lookup_gpu_perf(&g.name) {
        s += &format!(" — Tier {}/5 ({} GB/s, {})", p.tier, p.bw_gbs, p.name);
        if let Some(hint_w) = hint_weight_gb {
            if let Some((lo, hi)) = est_decode_tps(p, hint_w) {
                s += &format!(" — ~{:.0}–{:.0} tok/s-Hint für {:.1} GB", lo, hi, hint_w);
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::{CpuInfo, DiskInfo, GpuInfo, OsInfo, RamInfo};

    fn hw(vram_mb: Option<u64>, ram_available_mb: u64) -> HardwareInventory {
        HardwareInventory {
            cpu: CpuInfo { model: "test".into(), vendor: "test".into(), cores: 8, arch: "x86_64".into() },
            ram: RamInfo { total_mb: 32768, available_mb: ram_available_mb },
            gpus: vec![GpuInfo { vendor: "nvidia".into(), name: "Test GPU".into(), vram_mb, driver: None, source: "test".into(), ..Default::default() }],
            disks: vec![DiskInfo { device: "test".into(), size_mb: 512000 }],
            os: OsInfo { kernel: "test".into(), distro: "test".into() },
            scanned_at_epoch: 0,
            read_only: true,
        }
    }

    #[test]
    fn catalog_sanity() {
        let cat = model_catalog();
        assert!(cat.len() >= 20, "Katalog zu dünn: {}", cat.len());
        let ids: Vec<&str> = cat.iter().map(|m| m.id.as_str()).collect();
        let mut sorted = ids.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), ids.len(), "doppelte Modell-IDs");
        for m in &cat {
            assert!(!m.quants.is_empty(), "{} ohne Quantisierungen", m.id);
            assert_eq!(m.basis, THEORETICAL);
            for qv in &m.quants { assert!(qv.weight_gb > 0.0); }
        }
        assert!(engine_catalog().len() >= 4);
    }

    #[test]
    fn rank_10gb_gpu_coding_prefers_q4_midsize() {
        // RTX 3080-Klasse: 10 GB VRAM, Task=coding
        let res = rank_models(&hw(Some(10240), 24000), Some("coding"), 8192, "balanced", 10);
        assert!(!res.is_empty());
        let top = &res[0];
        assert!(top.fits_gpu, "Top-Empfehlung muss aufs GPU passen: {:?}", top);
        assert!(top.task_match);
        assert!(top.total_gb <= top.budget_gb + 0.001);
    }

    #[test]
    fn rank_task_filter_changes_result() {
        let coding = rank_models(&hw(Some(10240), 24000), Some("coding"), 8192, "balanced", 5);
        let vision = rank_models(&hw(Some(10240), 24000), Some("vision"), 8192, "balanced", 5);
        assert_ne!(coding[0].model_id, vision[0].model_id, "Task-Filter muss Wirkung zeigen");
    }

    #[test]
    fn rank_24gb_fits_large_models() {
        // limit=50: alle 25 Katalog-Modelle — der Headroom-Bonus rankt kleine
        // Modelle höher, das 32B muss aber als Fit-GPU-Ergebnis enthalten sein.
        let res = rank_models(&hw(Some(24576), 32000), None, 8192, "balanced", 50);
        assert!(res.iter().any(|r| r.model_id == "qwen3-32b" && r.fits_gpu), "32B Q4 muss auf 24 GB passen");
    }

    #[test]
    fn rank_no_gpu_cpu_only_small() {
        let res = rank_models(&hw(None, 16000), None, 4096, "speed", 10);
        // Ohne GPU: nur Offload-Fits über RAM; kleine Modelle müssen dabei sein
        assert!(!res.is_empty());
        assert!(res.iter().all(|r| r.fits_offload || r.fits_gpu));
        assert!(res.iter().any(|r| r.weight_gb <= 3.0), "kleine Modelle müssen für CPU-Vorschlag dabei sein");
    }

    #[test]
    fn offload_flag_when_ram_allows() {
        // 8 GB GPU, 32 GB frei: Qwen3-30B-A3B Q4 (18.6 GB) geht per Offload, nicht aufs GPU
        let res = rank_models(&hw(Some(8192), 32000), None, 4096, "balanced", 30);
        let a3b = res.iter().find(|r| r.model_id == "qwen3-30b-a3b");
        assert!(a3b.is_some(), "30B-A3B muss als Offload-Option erscheinen");
        let a = a3b.unwrap();
        assert!(!a.fits_gpu && a.fits_offload);
    }

    #[test]
    fn kv_cache_scaling() {
        let kv8k = kv_gb(36, 8, 128, 8192);
        let kv32k = kv_gb(36, 8, 128, 32768);
        assert!((kv32k / kv8k - 4.0).abs() < 0.01);
    }

    #[test]
    fn search_finds_by_name() {
        assert!(search("qwen3-8b").iter().any(|m| m.id == "qwen3-8b"));
        assert!(search("deepseek").len() >= 2);
        assert!(search("gibt-es-nicht").is_empty());
    }

    #[test]
    fn engine_recommendation_respects_gpu_and_moe() {
        let with_gpu = hw(Some(20480), 32000);
        let (prim, _alt, why) = recommend_engine(&with_gpu, None, false);
        assert!(!why.is_empty());
        assert_ne!(prim, "ollama", "GPU-System bekommt nicht automatisch ollama als primer");
        let no_gpu = hw(None, 8000);
        let (prim2, _, _) = recommend_engine(&no_gpu, None, false);
        assert_eq!(prim2, "ollama", "CPU-only → ollama als Einstieg");
        let (prim3, _, _) = recommend_engine(&with_gpu, None, true);
        assert!(prim3 == "strata" || prim3 == "llama.cpp", "MoE-Wunsch → MoE-fähige Engine");
    }

    #[test]
    fn engine_support_matrix() {
        let q = engine_support("qwen3-8b", None);
        assert!(q.llama_cpp);
        assert_eq!(q.ollama.as_deref(), Some("qwen3:8b"));
        assert!(q.strata.is_none(), "Dichte Modelle → kein Strata-Hinweis");
        let moe = engine_support("qwen3-30b-a3b", Some(3.3));
        assert!(moe.strata.is_some(), "MoE → Strata experimentell");
        assert_eq!(moe.ollama.as_deref(), Some("qwen3:30b-a3b"));
        let unknown = engine_support("gibt-es-nicht", None);
        assert!(unknown.llama_cpp && unknown.ollama.is_none());
        // Jeder Katalogeintrag muss eine Engine-Matrix haben
        for m in model_catalog() {
            assert!(m.engines.llama_cpp, "{} ohne llama.cpp-Support", m.id);
        }
    }

    #[test]
    fn gpu_perf_lookup_and_estimate() {
        let p = lookup_gpu_perf("NVIDIA GeForce RTX 3080").unwrap();
        assert_eq!(p.tier, 3);
        assert_eq!(p.bw_gbs, 760);
        let ti = lookup_gpu_perf("NVIDIA GeForce RTX 3080 Ti").unwrap();
        assert_eq!(ti.name, "RTX 3080 Ti", "längster Alias muss gewinnen");
        let super2060 = lookup_gpu_perf("NVIDIA GeForce RTX 2060 Super").unwrap();
        assert_eq!(super2060.name, "RTX 2060 Super/12GB");
        assert!(lookup_gpu_perf("Unobtanium 9000").is_none());
        let (lo, hi) = est_decode_tps(p, 5.0).unwrap();
        assert!(lo > 0.0 && lo < hi);
        // 7B-Q4 (~5 GB) auf 3080 (760 GB/s): Spanne in realistischem Band
        assert!(lo >= 50.0 && hi <= 160.0, "Spanne {lo}–{hi} unrealistisch");
        // Tabelle soll kuratiert, aber breit genug sein
        assert!(gpu_perf_table().len() >= 40, "Tier-Tabelle zu dünn");
    }

    #[test]
    fn gpu_line_contains_pcie_tier_and_hint() {
        let g = GpuInfo {
            vendor: "nvidia".into(), name: "NVIDIA GeForce RTX 3080".into(),
            vram_mb: Some(10240), driver: None, source: "test".into(),
            pcie_gen_max: Some(4), pcie_width: Some(16), ..Default::default()
        };
        let line = gpu_line(&g, Some(5.0));
        assert!(line.contains("PCIe 4 x16"), "{line}");
        assert!(line.contains("Tier 3/5"), "{line}");
        assert!(line.contains("tok/s-Hint"), "{line}");
        // Ohne PCIe-Daten bleibt die Zeile valide
        let g2 = GpuInfo { vendor: "nvidia".into(), name: "Unbekannt".into(), vram_mb: Some(4096), driver: None, source: "t".into(), ..Default::default() };
        let line2 = gpu_line(&g2, None);
        assert!(line2.contains("4096 MB VRAM") && !line2.contains("PCIe"), "{line2}");
    }
}
