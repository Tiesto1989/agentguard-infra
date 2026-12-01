//! Provider-Adapter-Schnittstelle: AgentGuard besitzt den Kern, Engines sind austauschbare Adapter.
//! Nicht unterstützte Methoden liefern explizit `Err(NotSupported)` — niemals erfundene Werte.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct NotSupported {
    pub provider: String,
    pub method: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub enum AdapterError {
    NotSupported(NotSupported),
    Detection(String),
    Probe(String),
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Capabilities {
    pub inspect: bool,
    pub benchmark: bool,
    pub recommend: bool,
    pub optimize: bool,
    pub rollback: bool,
    pub health_check: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProviderStatus {
    pub name: String,
    pub found: bool,
    pub version: Option<String>,
    pub endpoint: Option<String>,
    pub detected_via: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProviderInfo {
    pub name: String,
    pub engine: String,
    pub running_models: Vec<String>,
    pub config_path: Option<String>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchmarkSpec {
    pub prompt_tokens: usize,
    pub max_output_tokens: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct BenchmarkResult {
    pub provider: String,
    pub ttft_ms: Option<f64>,
    pub prefill_tps: Option<f64>,
    pub decode_tps: Option<f64>,
    pub peak_ram_mb: Option<u64>,
    pub peak_vram_mb: Option<u64>,
    pub measured_at_epoch: u64,
    pub metadata: serde_json::Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct Recommendation {
    pub id: String,
    pub current_state: String,
    pub bottleneck: String,
    pub action: String,
    pub expected_effect: String,
    pub risk: String,
    pub measurement_method: String,
    pub rollback_plan: String,
    pub kind: RecommendationKind,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub enum RecommendationKind {
    Theoretical,
    Measured,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OptimizationPlan {
    pub recommendation_id: String,
    pub dry_run: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct OptimizationOutcome {
    pub applied: bool,
    pub rolled_back: bool,
    pub before: Option<BenchmarkResult>,
    pub after: Option<BenchmarkResult>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub id: String,
    pub taken_at_epoch: u64,
    pub data: serde_json::Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct HealthStatus {
    pub provider: String,
    pub ok: bool,
    pub latency_ms: Option<u64>,
    pub details: String,
}

pub trait ProviderAdapter {
    fn name(&self) -> &str;
    fn detect(&self) -> Result<ProviderStatus, AdapterError>;
    fn inspect(&self) -> Result<ProviderInfo, AdapterError>;
    fn capabilities(&self) -> Capabilities;
    fn benchmark(&self, spec: &BenchmarkSpec) -> Result<BenchmarkResult, AdapterError>;
    fn recommend(&self, hw: &serde_json::Value) -> Result<Vec<Recommendation>, AdapterError>;
    fn optimize(&self, plan: &OptimizationPlan) -> Result<OptimizationOutcome, AdapterError>;
    fn rollback(&self, snapshot: &Snapshot) -> Result<(), AdapterError>;
    fn health_check(&self) -> Result<HealthStatus, AdapterError>;
}

pub mod discovery;
pub mod cloud;
pub mod adapters;

#[cfg(test)]
mod tests {
    use super::*;

    struct StubAdapter;

    impl ProviderAdapter for StubAdapter {
        fn name(&self) -> &str { "stub" }
        fn detect(&self) -> Result<ProviderStatus, AdapterError> {
            Ok(ProviderStatus { name: "stub".into(), found: true, version: None, endpoint: None, detected_via: vec!["test".into()] })
        }
        fn inspect(&self) -> Result<ProviderInfo, AdapterError> {
            Err(AdapterError::NotSupported(NotSupported { provider: "stub".into(), method: "inspect".into() }))
        }
        fn capabilities(&self) -> Capabilities { Capabilities::default() }
        fn benchmark(&self, _s: &BenchmarkSpec) -> Result<BenchmarkResult, AdapterError> {
            Err(AdapterError::NotSupported(NotSupported { provider: "stub".into(), method: "benchmark".into() }))
        }
        fn recommend(&self, _h: &serde_json::Value) -> Result<Vec<Recommendation>, AdapterError> {
            Err(AdapterError::NotSupported(NotSupported { provider: "stub".into(), method: "recommend".into() }))
        }
        fn optimize(&self, _p: &OptimizationPlan) -> Result<OptimizationOutcome, AdapterError> {
            Err(AdapterError::NotSupported(NotSupported { provider: "stub".into(), method: "optimize".into() }))
        }
        fn rollback(&self, _s: &Snapshot) -> Result<(), AdapterError> {
            Err(AdapterError::NotSupported(NotSupported { provider: "stub".into(), method: "rollback".into() }))
        }
        fn health_check(&self) -> Result<HealthStatus, AdapterError> {
            Ok(HealthStatus { provider: "stub".into(), ok: true, latency_ms: Some(1), details: "alive".into() })
        }
    }

    #[test]
    fn trait_not_supported_is_explicit() {
        let a = StubAdapter;
        let err = a.inspect().unwrap_err();
        assert_eq!(err, AdapterError::NotSupported(NotSupported { provider: "stub".into(), method: "inspect".into() }));
        assert!(a.benchmark(&BenchmarkSpec { prompt_tokens: 10, max_output_tokens: 10 }).is_err());
        assert!(a.optimize(&OptimizationPlan { recommendation_id: "r1".into(), dry_run: true }).is_err());
        assert!(a.health_check().is_ok());
        assert!(!a.capabilities().benchmark);
    }
}
