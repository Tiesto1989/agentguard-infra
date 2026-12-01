//! Konkrete Provider-Adapter. Engines sind austauschbar; nicht unterstützte Methoden
//! liefern explizit NotSupported (Benchmark/Optimierung kommen in M2/M3).

use crate::discovery::{detect, ProcessProbe, ProviderSpec, SystemProbe};
use agentguard_core::http::http_get;
use crate::{
    AdapterError, BenchmarkResult, BenchmarkSpec, Capabilities, HealthStatus, NotSupported,
    OptimizationOutcome, OptimizationPlan, ProviderAdapter, ProviderInfo, ProviderStatus,
    Recommendation, Snapshot,
};

pub struct EngineAdapter {
    spec: &'static ProviderSpec,
}

impl EngineAdapter {
    pub fn new(spec: &'static ProviderSpec) -> Self {
        EngineAdapter { spec }
    }

    fn endpoint(&self) -> Option<String> {
        self.spec.ports.first().map(|p| format!("http://127.0.0.1:{p}"))
    }
}

fn extract_model_names(body: &str) -> Vec<String> {
    let value: serde_json::Value = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(_) => return vec![],
    };
    let models = if let Some(arr) = value.get("data").and_then(|d| d.as_array()) {
        arr.clone()
    } else if let Some(arr) = value.get("models").and_then(|m| m.as_array()) {
        arr.clone()
    } else if let Some(arr) = value.as_array() {
        arr.clone()
    } else {
        return vec![];
    };
    models
        .iter()
        .filter_map(|m| {
            for key in ["name", "id", "model_name"] {
                if let Some(s) = m.get(key).and_then(|v| v.as_str()) {
                    return Some(s.to_string());
                }
            }
            None
        })
        .collect()
}

impl ProviderAdapter for EngineAdapter {
    fn name(&self) -> &str {
        self.spec.name
    }

    fn detect(&self) -> Result<ProviderStatus, AdapterError> {
        Ok(detect(self.spec, &SystemProbe))
    }

    fn inspect(&self) -> Result<ProviderInfo, AdapterError> {
        if self.spec.version_path.is_empty() {
            return Err(AdapterError::NotSupported(NotSupported {
                provider: self.spec.name.to_string(),
                method: "inspect".to_string(),
            }));
        }
        let endpoint = self
            .endpoint()
            .ok_or_else(|| AdapterError::Detection("no known endpoint".into()))?;
        let host = endpoint.replace("http://", "").split(':').next().unwrap_or("127.0.0.1").to_string();
        let port: u16 = endpoint.split(':').nth(2).and_then(|p| p.parse().ok()).unwrap_or(80);
        match http_get(&host, port, self.spec.version_path, 3000) {
            Ok(resp) if (200..300).contains(&resp.status) => Ok(ProviderInfo {
                name: self.spec.name.to_string(),
                engine: self.spec.name.to_string(),
                running_models: extract_model_names(&resp.body),
                config_path: None,
                notes: vec![format!("endpoint {endpoint}")],
            }),
            Ok(resp) => Err(AdapterError::Probe(format!("HTTP {} from {}", resp.status, endpoint))),
            Err(e) => Err(AdapterError::Probe(e)),
        }
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            inspect: !self.spec.version_path.is_empty(),
            benchmark: false, // M2
            recommend: false, // M2
            optimize: false,  // M3
            rollback: false,  // M3
            health_check: true,
        }
    }

    fn benchmark(&self, _spec: &BenchmarkSpec) -> Result<BenchmarkResult, AdapterError> {
        Err(AdapterError::NotSupported(NotSupported {
            provider: self.spec.name.to_string(),
            method: "benchmark".to_string(),
        }))
    }

    fn recommend(&self, _hw: &serde_json::Value) -> Result<Vec<Recommendation>, AdapterError> {
        Err(AdapterError::NotSupported(NotSupported {
            provider: self.spec.name.to_string(),
            method: "recommend".to_string(),
        }))
    }

    fn optimize(&self, _plan: &OptimizationPlan) -> Result<OptimizationOutcome, AdapterError> {
        Err(AdapterError::NotSupported(NotSupported {
            provider: self.spec.name.to_string(),
            method: "optimize".to_string(),
        }))
    }

    fn rollback(&self, _snapshot: &Snapshot) -> Result<(), AdapterError> {
        Err(AdapterError::NotSupported(NotSupported {
            provider: self.spec.name.to_string(),
            method: "rollback".to_string(),
        }))
    }

    fn health_check(&self) -> Result<HealthStatus, AdapterError> {
        if self.spec.ports.is_empty() {
            let found = SystemProbe.binary_on_path(self.spec.binaries[0]);
            return Ok(HealthStatus {
                provider: self.spec.name.to_string(),
                ok: found,
                latency_ms: None,
                details: if found { "binary present".into() } else { "not installed".into() },
            });
        }
        let port = self.spec.ports[0];
        let start = std::time::Instant::now();
        match http_get("127.0.0.1", port, self.spec.health_path, 3000) {
            Ok(resp) => Ok(HealthStatus {
                provider: self.spec.name.to_string(),
                ok: (200..300).contains(&resp.status),
                latency_ms: Some(start.elapsed().as_millis() as u64),
                details: format!("HTTP {} on :{port}", resp.status),
            }),
            Err(e) => Ok(HealthStatus {
                provider: self.spec.name.to_string(),
                ok: false,
                latency_ms: None,
                details: e,
            }),
        }
    }
}

pub fn all_adapters() -> Vec<EngineAdapter> {
    crate::discovery::PROVIDER_SPECS.iter().map(EngineAdapter::new).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adapters_exist_for_all_five_providers() {
        let adapters = all_adapters();
        assert_eq!(adapters.len(), 5);
        let names: Vec<&str> = adapters.iter().map(|a| a.name()).collect();
        assert!(names.contains(&"strata"));
        assert!(names.contains(&"llama.cpp"));
        assert!(names.contains(&"ollama"));
        assert!(names.contains(&"hermes"));
        assert!(names.contains(&"openclaw"));
    }

    #[test]
    fn strata_is_not_treated_as_llamacpp() {
        let adapters = all_adapters();
        let strata = adapters.iter().find(|a| a.name() == "strata").unwrap();
        let llama = adapters.iter().find(|a| a.name() == "llama.cpp").unwrap();
        assert_eq!(strata.spec.ports[0], 8280);
        assert_eq!(llama.spec.ports[0], 8080);
        assert_ne!(strata.name(), llama.name());
    }

    #[test]
    fn unimplemented_methods_return_not_supported() {
        let adapters = all_adapters();
        for a in &adapters {
            let err = a.benchmark(&BenchmarkSpec { prompt_tokens: 10, max_output_tokens: 10 }).unwrap_err();
            assert!(matches!(err, AdapterError::NotSupported(_)));
            assert!(matches!(a.optimize(&OptimizationPlan { recommendation_id: "x".into(), dry_run: true }).unwrap_err(), AdapterError::NotSupported(_)));
        }
    }

    #[test]
    fn live_health_checks_return_status() {
        for a in all_adapters() {
            let h = a.health_check().unwrap();
            assert_eq!(h.provider, a.name());
        }
    }

    #[test]
    fn model_name_extraction_handles_real_shapes() {
        assert_eq!(extract_model_names("{\"models\":[{\"name\":\"llama3\"}]}"), vec!["llama3"]);
        assert_eq!(extract_model_names("{\"data\":[{\"id\":\"swift-iq\"}]}"), vec!["swift-iq"]);
        assert!(extract_model_names("not json").is_empty());
    }
}
