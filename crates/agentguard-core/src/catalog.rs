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
                basis: model.basis.clone(), notes,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::{CpuInfo, DiskInfo, GpuInfo, OsInfo, RamInfo};

    fn hw(vram_mb: Option<u64>, ram_available_mb: u64) -> HardwareInventory {
        HardwareInventory {
            cpu: CpuInfo { model: "test".into(), vendor: "test".into(), cores: 8, arch: "x86_64".into() },
            ram: RamInfo { total_mb: 32768, available_mb: ram_available_mb },
            gpus: vec![GpuInfo { vendor: "nvidia".into(), name: "Test GPU".into(), vram_mb, driver: None, source: "test".into() }],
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
}
