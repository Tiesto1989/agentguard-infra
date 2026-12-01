//! Theoretischer VRAM-/KV-Cache-Kalkulator. Liefert ausdrücklich THEORETISCHE Werte
//! (kind = Theoretical). Gemessene Ist-Werte kommen aus der Benchmark-Engine (M2-02).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelSpec {
    pub name: String,
    pub params_b: f64,          // Gesamt-Parameter in Milliarden
    pub layers: usize,
    pub kv_heads: usize,        // KV-Heads (GQA: < attention heads)
    pub head_dim: usize,
    pub quant: String,          // fp16, q8, q6, q5, q4, q3, q2
    pub context: usize,         // Kontextfenster in Tokens
    pub moe: bool,              // Mixture-of-Experts
    pub active_params_b: Option<f64>, // bei MoE: aktive Parameter
    pub offload_layers: usize,  // Layer, die auf CPU ausgelagert werden
}

#[derive(Debug, Clone, Serialize)]
pub struct VramEstimate {
    pub model: String,
    pub weights_mb: f64,
    pub kv_cache_mb: f64,
    pub activations_mb: f64,
    pub runtime_overhead_mb: f64,
    pub total_vram_mb: f64,
    pub offloaded_weights_mb: f64,
    pub kind: String, // "theoretical"
    pub assumptions: Vec<String>,
}

fn quant_bytes(quant: &str) -> Option<f64> {
    match quant.to_lowercase().as_str() {
        "fp16" | "f16" => Some(2.0),
        "q8" | "iq8" => Some(1.0),
        "q6" | "q6_k" => Some(0.75),
        "q5" | "q5_k" => Some(0.625),
        "q4" | "q4_k" => Some(0.5),
        "q3" | "q3_k" => Some(0.375),
        "q2" | "q2_k" => Some(0.25),
        _ => None,
    }
}

pub fn estimate_vram(spec: &ModelSpec) -> Result<VramEstimate, String> {
    let bytes = quant_bytes(&spec.quant).ok_or_else(|| format!("unknown quant '{spec_quant}'", spec_quant = spec.quant))?;
    let weights_mb = spec.params_b * 1000.0 * bytes;
    // KV cache: 2 (K+V) * layers * kv_heads * head_dim * context * kv_bytes (fp16)
    let kv_cache_mb = 2.0 * spec.layers as f64 * spec.kv_heads as f64 * spec.head_dim as f64 * spec.context as f64 * 2.0 / 1024.0 / 1024.0;
    // Grobe Aktivierungsannahme: hidden ~ kv_heads * head_dim, fp16, proportional zu context
    let hidden = (spec.kv_heads * spec.head_dim) as f64;
    let activations_mb = spec.context as f64 * hidden * 2.0 * 2.0 / 1024.0 / 1024.0;
    let runtime_overhead_mb = 512.0;
    let offload_fraction = if spec.layers > 0 {
        (spec.offload_layers.min(spec.layers)) as f64 / spec.layers as f64
    } else {
        0.0
    };
    let offloaded_mb = weights_mb * offload_fraction;
    Ok(VramEstimate {
        model: spec.name.clone(),
        weights_mb: weights_mb - offloaded_mb,
        kv_cache_mb,
        activations_mb,
        runtime_overhead_mb,
        total_vram_mb: weights_mb - offloaded_mb + kv_cache_mb + activations_mb + runtime_overhead_mb,
        offloaded_weights_mb: offloaded_mb,
        kind: "theoretical".into(),
        assumptions: vec![
            "KV-Cache in FP16".into(),
            "Runtime-Overhead pauschal 512 MB".into(),
            if spec.moe { "MoE: alle Gewichte geladen, aktive Parameter nur für Compute".into() } else { "Dense-Modell".into() },
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculator_7b_fp16_reference() {
        let spec = ModelSpec { name: "llama-7b".into(), params_b: 7.0, layers: 32, kv_heads: 32, head_dim: 128, quant: "fp16".into(), context: 4096, moe: false, active_params_b: None, offload_layers: 0 };
        let e = estimate_vram(&spec).unwrap();
        // 7B FP16 weights = 14000 MB
        assert!((e.weights_mb - 14000.0).abs() < 1.0);
        // KV: 2*32*32*128*4096*2 bytes = 2048 MiB
        assert!((e.kv_cache_mb - 2048.0).abs() < 1.0);
        assert!(e.total_vram_mb > 16000.0);
        assert_eq!(e.kind, "theoretical");
    }

    #[test]
    fn calculator_quant_scaling() {
        let base = ModelSpec { name: "m".into(), params_b: 8.0, layers: 32, kv_heads: 8, head_dim: 128, quant: "q4".into(), context: 8192, moe: false, active_params_b: None, offload_layers: 0 };
        let q4 = estimate_vram(&base).unwrap();
        let mut fp = base.clone();
        fp.quant = "fp16".into();
        let f = estimate_vram(&fp).unwrap();
        assert!((q4.weights_mb - 4000.0).abs() < 1.0);
        assert!((f.weights_mb - 16000.0).abs() < 1.0);
    }

    #[test]
    fn calculator_offload_reduces_vram() {
        let spec = ModelSpec { name: "big".into(), params_b: 70.0, layers: 80, kv_heads: 8, head_dim: 128, quant: "q4".into(), context: 4096, moe: false, active_params_b: None, offload_layers: 40 };
        let e = estimate_vram(&spec).unwrap();
        assert!((e.offloaded_weights_mb - 17500.0).abs() < 1.0); // 70B*0.5B/param=35000MB, half offloaded
        assert!(e.total_vram_mb < 35000.0);
    }

    #[test]
    fn calculator_rejects_unknown_quant() {
        let spec = ModelSpec { name: "x".into(), params_b: 1.0, layers: 4, kv_heads: 4, head_dim: 64, quant: "q99".into(), context: 1024, moe: false, active_params_b: None, offload_layers: 0 };
        assert!(estimate_vram(&spec).is_err());
    }
}
