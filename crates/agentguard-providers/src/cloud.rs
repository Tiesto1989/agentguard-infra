//! Cloud-Adapter: OpenAI, Anthropic, Google Gemini, Custom OpenAI-Compatible.
//! - Datierte Preis-Tabellen (Quelle + Stand)
//! - Hartes Kostenlimit vor jedem geplanten Run
//! - Strikte Secret-Maskierung: API-Keys erscheinen niemals in Logs/Reports/Screenshots
//! - Keine automatischen kostenpflichtigen Calls: benchmark() ist NotSupported ohne Freigabe.

use crate::{
    AdapterError, BenchmarkResult, BenchmarkSpec, Capabilities, HealthStatus, NotSupported,
    OptimizationOutcome, OptimizationPlan, ProviderAdapter, ProviderInfo, ProviderStatus,
    Recommendation, Snapshot,
};

#[derive(Debug, Clone)]
pub struct PriceEntry {
    pub provider: &'static str,
    pub model: &'static str,
    pub input_per_1m: f64,
    pub output_per_1m: f64,
    pub as_of: &'static str,
    pub source: &'static str,
}

// Stand: 2026-11-14/2026-11-30, USD pro Million Tokens.
// Quellen: offizielle Pricing-Pages (platform.claude.com, fusr.ai 28.10.2026,
// labible-ia.fr 30.11.2026, apicost.app 14.11.2026). Vor Abrechnung stets neu prüfen.
pub const PRICE_TABLE: &[PriceEntry] = &[
    PriceEntry { provider: "openai", model: "gpt-5.5", input_per_1m: 5.0, output_per_1m: 30.0, as_of: "2026-10-28", source: "fusr.ai/llm-api-pricing" },
    PriceEntry { provider: "openai", model: "gpt-5-mini", input_per_1m: 0.25, output_per_1m: 2.0, as_of: "2026-10-28", source: "fusr.ai/llm-api-pricing" },
    PriceEntry { provider: "openai", model: "gpt-4o-mini", input_per_1m: 0.15, output_per_1m: 0.6, as_of: "2026-11-14", source: "apicost.app/pricing" },
    PriceEntry { provider: "openai", model: "gpt-4o", input_per_1m: 2.5, output_per_1m: 10.0, as_of: "2026-11-14", source: "apicost.app/pricing" },
    PriceEntry { provider: "anthropic", model: "claude-sonnet-5.5", input_per_1m: 2.0, output_per_1m: 10.0, as_of: "2026-11-22", source: "platform.claude.com/docs/en/about-claude/pricing" },
    PriceEntry { provider: "anthropic", model: "claude-haiku-5.5", input_per_1m: 0.1, output_per_1m: 0.5, as_of: "2026-11-22", source: "platform.claude.com/docs/en/about-claude/pricing" },
    PriceEntry { provider: "anthropic", model: "claude-opus-5.5", input_per_1m: 4.0, output_per_1m: 20.0, as_of: "2026-11-22", source: "platform.claude.com/docs/en/about-claude/pricing" },
    PriceEntry { provider: "google", model: "gemini-2.5-flash", input_per_1m: 0.3, output_per_1m: 1.2, as_of: "2026-10-28", source: "fusr.ai (Google-Preisvergleich) — vor Nutzung verifizieren" },
];

pub fn lookup_price(provider: &str, model: &str) -> Option<&'static PriceEntry> {
    PRICE_TABLE.iter().find(|p| p.provider == provider && p.model == model)
}

pub fn estimate_cost_usd(provider: &str, model: &str, prompt_tokens: usize, completion_tokens: usize) -> Result<f64, String> {
    let p = lookup_price(provider, model).ok_or_else(|| format!("no dated price entry for {provider}/{model}"))?;
    Ok(prompt_tokens as f64 / 1_000_000.0 * p.input_per_1m + completion_tokens as f64 / 1_000_000.0 * p.output_per_1m)
}

/// Maskierung: nur Prefix/Suffix sichtbar, niemals der volle Key.
pub fn mask_secret(key: &str) -> String {
    if key.len() <= 8 {
        return "****".to_string();
    }
    let prefix = &key[..4];
    let suffix = &key[key.len() - 4..];
    format!("{prefix}…{suffix} (masked, len {})", key.len())
}

#[derive(Debug, Clone)]
pub struct CloudAdapter {
    pub provider: String,
    pub base_url: String,
    pub api_key_env: String,
    pub model: String,
    pub max_cost_usd: f64,
}

impl CloudAdapter {
    pub fn openai(model: &str) -> Self {
        CloudAdapter { provider: "openai".into(), base_url: "https://api.openai.com".into(), api_key_env: "OPENAI_API_KEY".into(), model: model.into(), max_cost_usd: 1.0 }
    }
    pub fn anthropic(model: &str) -> Self {
        CloudAdapter { provider: "anthropic".into(), base_url: "https://api.anthropic.com".into(), api_key_env: "ANTHROPIC_API_KEY".into(), model: model.into(), max_cost_usd: 1.0 }
    }
    pub fn gemini(model: &str) -> Self {
        CloudAdapter { provider: "google".into(), base_url: "https://generativelanguage.googleapis.com".into(), api_key_env: "GOOGLE_API_KEY".into(), model: model.into(), max_cost_usd: 1.0 }
    }
    pub fn custom(base_url: &str, key_env: &str, model: &str) -> Self {
        CloudAdapter { provider: "custom-openai-compatible".into(), base_url: base_url.into(), api_key_env: key_env.into(), model: model.into(), max_cost_usd: 1.0 }
    }

    fn has_key(&self) -> bool {
        std::env::var(&self.api_key_env).map(|v| !v.is_empty()).unwrap_or(false)
    }
}

impl ProviderAdapter for CloudAdapter {
    fn name(&self) -> &str {
        &self.provider
    }

    fn detect(&self) -> Result<ProviderStatus, AdapterError> {
        Ok(ProviderStatus {
            name: self.provider.clone(),
            found: self.has_key(),
            version: None,
            endpoint: Some(self.base_url.clone()),
            detected_via: if self.has_key() { vec![format!("env:{} (masked)", self.api_key_env)] } else { vec![] },
        })
    }

    fn inspect(&self) -> Result<ProviderInfo, AdapterError> {
        Ok(ProviderInfo {
            name: self.provider.clone(),
            engine: "openai-compatible".into(),
            running_models: vec![self.model.clone()],
            config_path: None,
            notes: vec![format!("key env: {}", mask_secret(&self.api_key_env))],
        })
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities { inspect: true, benchmark: false, recommend: true, optimize: false, rollback: false, health_check: true }
    }

    fn benchmark(&self, spec: &BenchmarkSpec) -> Result<BenchmarkResult, AdapterError> {
        // Kostenlimit vor jedem potenziellen Call. Ohne Freigabe/Key: NotSupported.
        if !self.has_key() {
            return Err(AdapterError::NotSupported(NotSupported { provider: self.provider.clone(), method: "benchmark".into() }));
        }
        let cost = estimate_cost_usd(&self.provider, &self.model, spec.prompt_tokens, spec.max_output_tokens);
        match cost {
            Ok(c) if c > self.max_cost_usd => Err(AdapterError::Probe(format!("cost estimate {} USD exceeds hard limit {} USD — blocked", c, self.max_cost_usd))),
            _ => Err(AdapterError::NotSupported(NotSupported { provider: self.provider.clone(), method: "benchmark".into() })),
        }
    }

    fn recommend(&self, _hw: &serde_json::Value) -> Result<Vec<Recommendation>, AdapterError> {
        let price = lookup_price(&self.provider, &self.model);
        let effect = match price {
            Some(p) => format!("Kosten pro 1M Tokens: Input {} USD / Output {} USD (Stand {})", p.input_per_1m, p.output_per_1m, p.as_of),
            None => "keine datierte Preisinformation verfügbar".into(),
        };
        Ok(vec![Recommendation {
            id: format!("cloud-{}-{}", self.provider, self.model),
            current_state: format!("Cloud-Adapter {} ({})", self.provider, self.model),
            bottleneck: "Kosten-/Latenzvergleich gegen lokale Engine".into(),
            action: "Kosten pro Benchmark-Lauf gegen lokale Decode-Rate rechnen".into(),
            expected_effect: effect,
            risk: "Preisänderungen des Providers".into(),
            measurement_method: "Preis-Tabelle (datiert) x gemessene Tokenzahlen".into(),
            rollback_plan: "Adapter deaktivieren — keine Zustandsänderung".into(),
            kind: crate::RecommendationKind::Theoretical,
        }])
    }

    fn optimize(&self, _plan: &OptimizationPlan) -> Result<OptimizationOutcome, AdapterError> {
        Err(AdapterError::NotSupported(NotSupported { provider: self.provider.clone(), method: "optimize".into() }))
    }

    fn rollback(&self, _snapshot: &Snapshot) -> Result<(), AdapterError> {
        Err(AdapterError::NotSupported(NotSupported { provider: self.provider.clone(), method: "rollback".into() }))
    }

    fn health_check(&self) -> Result<HealthStatus, AdapterError> {
        Ok(HealthStatus {
            provider: self.provider.clone(),
            ok: self.has_key(),
            latency_ms: None,
            details: if self.has_key() { "API key present (masked)".into() } else { "no API key configured".into() },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_masking_never_leaks_full_key() {
        let key = "sk-secret-1234567890abcdef";
        let masked = mask_secret(key);
        assert!(!masked.contains(key));
        assert!(masked.contains("masked"));
        assert_eq!(mask_secret("short"), "****");
    }

    #[test]
    fn report_contains_only_masked_keys() {
        let key = "sk-very-secret-abcdef123456";
        std::env::set_var("TEST_CLOUD_KEY", key);
        let adapter = CloudAdapter::custom("http://localhost:9999", "TEST_CLOUD_KEY", "test-model");
        let status = adapter.detect().unwrap();
        let report = serde_json::to_string(&status).unwrap();
        assert!(!report.contains(key), "raw key leaked in report: {report}");
        let info = adapter.inspect().unwrap();
        let info_report = serde_json::to_string(&info).unwrap();
        assert!(!info_report.contains(key));
        std::env::remove_var("TEST_CLOUD_KEY");
    }

    #[test]
    fn cost_estimation_math() {
        let c = estimate_cost_usd("openai", "gpt-4o-mini", 1_000_000, 500_000).unwrap();
        assert!((c - (0.15 + 0.3)).abs() < 1e-9);
        assert!(estimate_cost_usd("openai", "unknown-model", 10, 10).is_err());
    }

    #[test]
    fn hard_cost_limit_blocks_expensive_runs() {
        std::env::set_var("TEST_CLOUD_KEY2", "sk-x");
        let adapter = CloudAdapter { provider: "openai".into(), base_url: "http://localhost".into(), api_key_env: "TEST_CLOUD_KEY2".into(), model: "gpt-4o".into(), max_cost_usd: 0.001 };
        let err = adapter.benchmark(&BenchmarkSpec { prompt_tokens: 100_000, max_output_tokens: 10_000 }).unwrap_err();
        assert!(format!("{err:?}").contains("exceeds hard limit"));
        std::env::remove_var("TEST_CLOUD_KEY2");
    }

    #[test]
    fn cloud_benchmark_requires_approval_path() {
        // ohne Key: explizit NotSupported, kein stiller Call
        let adapter = CloudAdapter::openai("gpt-4o-mini");
        let err = adapter.benchmark(&BenchmarkSpec { prompt_tokens: 10, max_output_tokens: 10 }).unwrap_err();
        assert!(matches!(err, AdapterError::NotSupported(_)));
    }
}
