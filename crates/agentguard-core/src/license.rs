//! Offline-Lizenzierung: Ed25519-signierte Lizenzschlüssel, Feature-Matrix pro Produktstufe.
//! Kein Lizenzserver nötig, keine Telemetrie. Private Key bleibt beim Hersteller.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey, Verifier};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct License {
    pub product: String,
    pub tier: String, // starter | basic | advanced | pro | complete
    pub device_id: String,
    pub issued_at_epoch: u64,
    pub expires_at_epoch: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedLicense {
    pub license: License,
    pub signature_hex: String,
}

static FEATURES: &[(&str, &[&str])] = &[
    ("starter", &["cli", "hardware_inventory", "linux_diagnosis", "basic_discovery", "json_report"]),
    ("basic", &["cli", "hardware_inventory", "linux_diagnosis", "basic_discovery", "json_report", "web_ui", "provider_adapters", "model_calculator", "recommendations", "health_checks"]),
    ("advanced", &["cli", "hardware_inventory", "linux_diagnosis", "basic_discovery", "json_report", "web_ui", "provider_adapters", "model_calculator", "recommendations", "health_checks", "benchmark_engine", "cloud_compare", "cost_analysis", "rule_engine", "manual_optimization"]),
    ("pro", &["cli", "hardware_inventory", "linux_diagnosis", "basic_discovery", "json_report", "web_ui", "provider_adapters", "model_calculator", "recommendations", "health_checks", "benchmark_engine", "cloud_compare", "cost_analysis", "rule_engine", "manual_optimization", "auto_optimization", "continuous_monitoring", "security_audit", "auto_updates", "api"]),
    ("complete", &["cli", "hardware_inventory", "linux_diagnosis", "basic_discovery", "json_report", "web_ui", "provider_adapters", "model_calculator", "recommendations", "health_checks", "benchmark_engine", "cloud_compare", "cost_analysis", "rule_engine", "manual_optimization", "auto_optimization", "continuous_monitoring", "security_audit", "auto_updates", "api", "multi_system", "unlimited_devices", "profiles", "advanced_reports"]),
];

static DEVICE_LIMITS: &[(&str, usize)] = &[
    ("starter", 1), ("basic", 3), ("advanced", 5), ("pro", 10), ("complete", usize::MAX),
];

static PRICES_EUR: &[(&str, u32)] = &[
    ("starter", 19), ("basic", 39), ("advanced", 79), ("pro", 129), ("complete", 199),
];

pub fn features_for(tier: &str) -> Vec<String> {
    FEATURES.iter().find(|(t, _)| *t == tier).map(|(_, f)| f.iter().map(|s| s.to_string()).collect()).unwrap_or_default()
}

pub fn device_limit(tier: &str) -> usize {
    DEVICE_LIMITS.iter().find(|(t, _)| *t == tier).map(|(_, n)| *n).unwrap_or(0)
}

pub fn price_eur(tier: &str) -> u32 {
    PRICES_EUR.iter().find(|(t, _)| *t == tier).map(|(_, p)| *p).unwrap_or(0)
}

pub fn issue_license(license: &License, signer: &SigningKey) -> SignedLicense {
    let sig = signer.sign(serde_json::to_string(license).unwrap().as_bytes());
    SignedLicense { license: license.clone(), signature_hex: sig.to_bytes().iter().map(|b| format!("{b:02x}")).collect() }
}

pub fn validate(signed: &SignedLicense, trusted: &VerifyingKey, now_epoch: u64) -> Result<(), String> {
    let bytes: Vec<u8> = signed.signature_hex.as_bytes().chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap_or("00"), 16).unwrap_or(0)).collect();
    if bytes.len() != 64 { return Err("invalid signature length".into()); }
    let mut arr = [0u8; 64];
    arr.copy_from_slice(&bytes);
    trusted.verify(serde_json::to_string(&signed.license).unwrap().as_bytes(), &Signature::from_bytes(&arr))
        .map_err(|_| String::from("license signature invalid"))?;
    if signed.license.expires_at_epoch < now_epoch { return Err("license expired".into()); }
    if !FEATURES.iter().any(|(t, _)| *t == signed.license.tier) { return Err("unknown tier".into()); }
    Ok(())
}

pub fn feature_allowed(signed: &SignedLicense, feature: &str) -> bool {
    features_for(&signed.license.tier).iter().any(|f| f == feature)
}

/// Importiere eine signierte Lizenz aus einem JSON-String, validiere sie
/// offline (Signatur + Ablauf + Tier) und gib das validierte Objekt zurück.
/// Speichert nichts selbst — der Aufrufer entscheidet, wohin die Datei geschrieben wird.
pub fn import_license(json_str: &str, trusted: &VerifyingKey, now_epoch: u64) -> Result<SignedLicense, String> {
    let signed: SignedLicense = serde_json::from_str(json_str)
        .map_err(|e| format!("invalid license JSON: {e}"))?;
    validate(&signed, trusted, now_epoch)?;
    Ok(signed)
}

/// Löse den Speicherpfad für die aktive Lizenz auf (Reihenfolge:
/// 1. AGENTGUARD_LICENSE Env, 2. ./license.json, 3. ~/.agentguard/license.json).
pub fn default_license_path() -> String {
    if let Ok(p) = std::env::var("AGENTGUARD_LICENSE") {
        return p;
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let explicit = format!("{home}/.agentguard/license.json");
    if std::path::Path::new(&explicit).exists() {
        return explicit;
    }
    "license.json".to_string()
}

/// Schreibe eine signierte Lizenz als JSON an den Standard-Lizenzpfad.
pub fn save_license(signed: &SignedLicense) -> Result<(), String> {
    let path = default_license_path();
    if let Some(parent) = std::path::Path::new(&path).parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("cannot create license dir: {e}"))?;
    }
    let json = serde_json::to_string_pretty(signed)
        .map_err(|e| format!("license serialization failed: {e}"))?;
    std::fs::write(&path, json).map_err(|e| format!("cannot write license to {path}: {e}"))?;
    Ok(())
}

/// Lade und valideiere die Lizenz vom Standardpfad (ohne expliziten Pfad-Argument).
pub fn load_default_license(trusted: &VerifyingKey, now_epoch: u64) -> Result<SignedLicense, String> {
    let path = default_license_path();
    let text = std::fs::read_to_string(&path)
        .map_err(|_| format!("no license file at {path}"))?;
    let signed: SignedLicense = serde_json::from_str(&text)
        .map_err(|e| format!("invalid license JSON: {e}"))?;
    validate(&signed, trusted, now_epoch)?;
    Ok(signed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tier_gating_is_exact() {
        let key = SigningKey::from_bytes(&[3u8; 32]);
        let lic = License { product: "AgentGuard".into(), tier: "starter".into(), device_id: "dev-1".into(), issued_at_epoch: 1, expires_at_epoch: 9999999999 };
        let signed = issue_license(&lic, &key);
        validate(&signed, &key.verifying_key(), 100).unwrap();
        assert!(feature_allowed(&signed, "cli"));
        assert!(!feature_allowed(&signed, "benchmark_engine"));
        let pro = License { product: "AgentGuard".into(), tier: "pro".into(), device_id: "dev-2".into(), issued_at_epoch: 1, expires_at_epoch: 9999999999 };
        let sp = issue_license(&pro, &key);
        assert!(feature_allowed(&sp, "auto_optimization"));
        assert!(!feature_allowed(&sp, "unlimited_devices"));
    }

    #[test]
    fn tampered_tier_fails_signature() {
        let key = SigningKey::from_bytes(&[3u8; 32]);
        let lic = License { product: "AgentGuard".into(), tier: "starter".into(), device_id: "d".into(), issued_at_epoch: 1, expires_at_epoch: 9999999999 };
        let mut signed = issue_license(&lic, &key);
        signed.license.tier = "complete".into(); // Upgrade ohne neue Signatur
        assert!(validate(&signed, &key.verifying_key(), 100).is_err());
    }

    #[test]
    fn expired_license_fails() {
        let key = SigningKey::from_bytes(&[3u8; 32]);
        let lic = License { product: "AgentGuard".into(), tier: "basic".into(), device_id: "d".into(), issued_at_epoch: 1, expires_at_epoch: 100 };
        let signed = issue_license(&lic, &key);
        assert!(validate(&signed, &key.verifying_key(), 200).is_err());
    }

    #[test]
    fn prices_and_limits_match_spec() {
        assert_eq!(price_eur("starter"), 19);
        assert_eq!(price_eur("basic"), 39);
        assert_eq!(price_eur("advanced"), 79);
        assert_eq!(price_eur("pro"), 129);
        assert_eq!(price_eur("complete"), 199);
        assert_eq!(device_limit("starter"), 1);
        assert_eq!(device_limit("basic"), 3);
        assert_eq!(device_limit("advanced"), 5);
        assert_eq!(device_limit("pro"), 10);
    }
}
