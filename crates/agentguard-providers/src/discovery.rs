//! Provider-Discovery: Prozess-/Port-/HTTP-basiert, testbar durch injizierbare Probes.
//! Strata ist ein EIGENER Provider (Port 8280, Reasoning-Fallback), nicht llama.cpp.

use agentguard_core::http::http_get;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct ProviderSpec {
    pub name: &'static str,
    pub binaries: &'static [&'static str],
    pub ports: &'static [u16],
    pub health_path: &'static str,
    pub version_path: &'static str,
}

pub const PROVIDER_SPECS: &[ProviderSpec] = &[
    ProviderSpec { name: "strata", binaries: &["strata", "strata-server"], ports: &[8280], health_path: "/health", version_path: "/v1/models" },
    ProviderSpec { name: "llama.cpp", binaries: &["llama-server"], ports: &[8080, 8000], health_path: "/health", version_path: "/version" },
    ProviderSpec { name: "ollama", binaries: &["ollama"], ports: &[11434], health_path: "/api/version", version_path: "/api/version" },
    ProviderSpec { name: "hermes", binaries: &["hermes"], ports: &[], health_path: "", version_path: "" },
    ProviderSpec { name: "openclaw", binaries: &["openclaw"], ports: &[], health_path: "", version_path: "" },
];

pub trait ProcessProbe {
    fn binary_on_path(&self, name: &str) -> bool;
}

pub struct SystemProbe;

impl ProcessProbe for SystemProbe {
    fn binary_on_path(&self, name: &str) -> bool {
        let path = std::env::var("PATH").unwrap_or_default();
        for dir in path.split(':') {
            let candidate = PathBuf::from(dir).join(name);
            if candidate.is_file() {
                if let Ok(meta) = std::fs::metadata(&candidate) {
                    // executable bit check via mode
                    let mode = meta.permissions().mode();
                    if mode & 0o111 != 0 {
                        return true;
                    }
                }
            }
        }
        false
    }
}

pub fn detect(spec: &ProviderSpec, probe: &dyn ProcessProbe) -> crate::ProviderStatus {
    let mut via = Vec::new();
    let mut endpoint = None;
    let mut version = None;
    for b in spec.binaries {
        if probe.binary_on_path(b) {
            via.push(format!("binary:{b}"));
        }
    }
    for &p in spec.ports {
        if spec.health_path.is_empty() {
            continue;
        }
        if let Ok(resp) = http_get("127.0.0.1", p, spec.health_path, 2000) {
            if (200..300).contains(&resp.status) {
                via.push(format!("port:{p}"));
                endpoint = Some(format!("http://127.0.0.1:{p}"));
                if !spec.version_path.is_empty() {
                    if let Ok(v) = http_get("127.0.0.1", p, spec.version_path, 2000) {
                        let trimmed: String = v.body.chars().take(120).collect();
                        version = Some(trimmed);
                    }
                }
                break;
            }
        }
    }
    crate::ProviderStatus {
        name: spec.name.to_string(),
        found: !via.is_empty(),
        version,
        endpoint,
        detected_via: via,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeProbe {
        names: Vec<String>,
    }
    impl ProcessProbe for FakeProbe {
        fn binary_on_path(&self, name: &str) -> bool {
            self.names.iter().any(|n| n == name)
        }
    }

    #[test]
    fn discovery_finds_provider_via_fake_binary() {
        let fake = FakeProbe { names: vec!["ollama".into()] };
        let spec = PROVIDER_SPECS.iter().find(|s| s.name == "ollama").unwrap();
        let status = detect(spec, &fake);
        assert!(status.found);
        assert!(status.detected_via.iter().any(|v| v == "binary:ollama"));
    }

    #[test]
    fn discovery_reports_not_found_without_signals() {
        let fake = FakeProbe { names: vec![] };
        let spec = PROVIDER_SPECS.iter().find(|s| s.name == "openclaw").unwrap();
        let status = detect(spec, &fake);
        assert!(!status.found);
    }

    #[test]
    fn discovery_live_scan_all_specs_ok() {
        let probe = SystemProbe;
        let mut found = 0;
        for spec in PROVIDER_SPECS {
            let status = detect(spec, &probe);
            if status.found {
                found += 1;
            }
        }
        // this host runs at least one of strata/hermes — live discovery must find >= 1
        assert!(found >= 1, "live discovery found no provider on this host");
    }
}
