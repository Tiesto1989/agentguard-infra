//! Regel-Engine für wiederkehrende Health-/Speicher-/Temperatur-/Kosten-Checks (read-only).

use crate::hardware::HardwareInventory;
use serde::{Deserialize, Serialize};
use std::fs;

#[derive(Debug, Clone, Serialize)]
pub struct Alert {
    pub rule: String,
    pub severity: String, // info | warning | critical
    pub message: String,
    pub value: String,
}

pub fn check_memory(hw: &HardwareInventory) -> Vec<Alert> {
    let mut a = Vec::new();
    if hw.ram.available_mb < 1_000 {
        a.push(Alert { rule: "memory".into(), severity: "critical".into(), message: "RAM verfügbar unter 1 GB".into(), value: format!("{} MB", hw.ram.available_mb) });
    } else if hw.ram.available_mb < 4_000 {
        a.push(Alert { rule: "memory".into(), severity: "warning".into(), message: "RAM verfügbar unter 4 GB".into(), value: format!("{} MB", hw.ram.available_mb) });
    }
    a
}

/// Read-only Temperaturzones lesen (Milligrad Celsius).
pub fn check_temperature() -> Vec<Alert> {
    let mut a = Vec::new();
    let zones = match fs::read_dir("/sys/class/thermal") {
        Ok(rd) => rd,
        Err(_) => return a,
    };
    for zone in zones.flatten() {
        let temp_path = zone.path().join("temp");
        if let Ok(text) = fs::read_to_string(&temp_path) {
            if let Ok(milli) = text.trim().parse::<u64>() {
                let c = milli as f64 / 1000.0;
                if c > 85.0 {
                    a.push(Alert { rule: "temperature".into(), severity: "critical".into(), message: format!("Zone {} über 85 °C", zone.path().display()), value: format!("{c:.1} °C") });
                } else if c > 70.0 {
                    a.push(Alert { rule: "temperature".into(), severity: "warning".into(), message: format!("Zone {} über 70 °C", zone.path().display()), value: format!("{c:.1} °C") });
                }
            }
        }
    }
    a
}

/// Provider-Status: name -> status string ("running", "down", "not_found", ...).
pub fn check_provider_health(providers: &[(String, String)]) -> Vec<Alert> {
    providers
        .iter()
        .filter(|(_, s)| s != "running" && s != "healthy")
        .map(|(n, s)| Alert { rule: "health".into(), severity: "info".into(), message: format!("Provider '{n}' nicht aktiv"), value: s.clone() })
        .collect()
}

pub fn check_cost(monthly_cost_eur: f64, budget_eur: f64) -> Vec<Alert> {
    if monthly_cost_eur > budget_eur {
        vec![Alert { rule: "cost".into(), severity: "critical".into(), message: "Cloud-Kosten über Budget".into(), value: format!("{:.2} € > {:.2} €", monthly_cost_eur, budget_eur) }]
    } else {
        vec![]
    }
}

/// Drift-Check (Wunschliste #4: Trends statt Momentaufnahme).
/// samples: (metrik_name, gemessen_at_epoch, wert). Pro Metrik wird ältester
/// vs. neuester Wert verglichen; Degradation >= threshold_pct -> Alert.
/// Metrik-Beispiele: "decode_tps:<provider>/<modell>", "ttft_ms:<provider>/<modell>".
pub fn check_drift(samples: &[(String, i64, f64)], threshold_pct: f64) -> Vec<Alert> {
    use std::collections::BTreeMap;
    let mut by_metric: BTreeMap<String, Vec<(i64, f64)>> = BTreeMap::new();
    for (m, t, v) in samples {
        by_metric.entry(m.clone()).or_default().push((*t, *v));
    }
    let mut alerts = Vec::new();
    for (metric, mut pts) in by_metric {
        if pts.len() < 2 { continue; }
        pts.sort_by_key(|p| p.0);
        let first = pts.first().unwrap().1;
        let last = pts.last().unwrap().1;
        if first <= 0.0 { continue; }
        // Richtung-aware: Latency-Metriken (ttft_ms, *_latency) sind besser, wenn SINKEND;
        // Durchsatz-Metriken (decode_tps) besser, wenn STEIGEND.
        let lower_better = metric.starts_with("ttft_ms") || metric.contains("_latency");
        let raw_change_pct = (last - first) / first * 100.0;
        let degradation_pct = if lower_better { raw_change_pct } else { -raw_change_pct };
        if degradation_pct >= threshold_pct {
            let severity = if degradation_pct >= threshold_pct * 2.0 { "critical" } else { "warning" };
            alerts.push(Alert {
                rule: format!("drift:{metric}"),
                severity: severity.into(),
                message: format!("{} degradiert um {:.1}% (ältester {:.2} → neuester {:.2}, {} Messungen)", metric, degradation_pct, first, last, pts.len()),
                value: format!("{:.1}%", -degradation_pct),
            });
        }
    }
    alerts
}

pub fn evaluate_all(hw: &HardwareInventory, providers: &[(String, String)], monthly_cost: f64, budget: f64) -> Vec<Alert> {
    let mut a = check_memory(hw);
    a.extend(check_temperature());
    a.extend(check_provider_health(providers));
    a.extend(check_cost(monthly_cost, budget));
    a
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::{CpuInfo, RamInfo, GpuInfo, DiskInfo, OsInfo};

    fn hw(avail: u64) -> HardwareInventory {
        HardwareInventory {
            cpu: CpuInfo { model: "t".into(), vendor: "x".into(), cores: 2, arch: "x86_64".into() },
            ram: RamInfo { total_mb: 16000, available_mb: avail },
            gpus: vec![GpuInfo { vendor: "nvidia".into(), name: "G".into(), vram_mb: Some(10000), driver: None, source: "t".into(), ..Default::default() }],
            disks: vec![DiskInfo { device: "sda".into(), size_mb: 100000 }],
            os: OsInfo { kernel: "6".into(), distro: "T".into() },
            scanned_at_epoch: 0,
            read_only: true,
        }
    }

    #[test]
    fn memory_thresholds() {
        assert_eq!(check_memory(&hw(500)).len(), 1);
        assert_eq!(check_memory(&hw(3000)).len(), 1);
        assert_eq!(check_memory(&hw(10000)).len(), 0);
    }

    #[test]
    fn cost_alert() {
        assert_eq!(check_cost(120.0, 100.0).len(), 1);
        assert_eq!(check_cost(50.0, 100.0).len(), 0);
    }

    #[test]
    fn health_alerts() {
        let p = vec![("strata".to_string(), "running".to_string()), ("ollama".to_string(), "not_found".to_string())];
        let a = check_provider_health(&p);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].value, "not_found");
    }

    #[test]
    fn drift_detection() {
        let s = vec![
            ("decode_tps:a/b".to_string(), 100, 30.0),
            ("decode_tps:a/b".to_string(), 200, 28.0),
            ("decode_tps:a/b".to_string(), 300, 24.0),
        ];
        let a = check_drift(&s, 15.0);
        assert_eq!(a.len(), 1, "30->24 tok/s = -20% muss als Drift erkannt werden");
        assert_eq!(a[0].severity, "warning");
        assert!(a[0].message.contains("20.0"), "Message nennt den Prozentsatz: {}", a[0].message);
        // Stabil -> kein Alert
        let stable = vec![("m".to_string(), 1, 30.0), ("m".to_string(), 2, 30.5)];
        assert!(check_drift(&stable, 15.0).is_empty());
        // Einzel-Messung -> kein Alert
        assert!(check_drift(&[("m".to_string(), 1, 30.0)], 15.0).is_empty());
        // >= 2x Schwelle -> critical (30->14 = -53%)
        let crit = vec![("m".to_string(), 1, 30.0), ("m".to_string(), 2, 14.0)];
        let a2 = check_drift(&crit, 15.0);
        assert_eq!(a2.len(), 1);
        assert_eq!(a2[0].severity, "critical");
        // Verbesserung -> kein Alert
        let better = vec![("m".to_string(), 1, 20.0), ("m".to_string(), 2, 40.0)];
        assert!(check_drift(&better, 15.0).is_empty());
        // TTFT-Richtung: Sinken = Verbesserung (500 -> 216 ms)
        let ttft_good = vec![("ttft_ms:a/b".to_string(), 1, 500.0), ("ttft_ms:a/b".to_string(), 2, 216.0)];
        assert!(check_drift(&ttft_good, 15.0).is_empty(), "TTFT-Rückgang ist Verbesserung");
        // TTFT-Richtung: Steigen = Degradation (200 -> 400 ms = +100% >= 2x Schwelle)
        let ttft_bad = vec![("ttft_ms:a/b".to_string(), 1, 200.0), ("ttft_ms:a/b".to_string(), 2, 400.0)];
        let a3 = check_drift(&ttft_bad, 15.0);
        assert_eq!(a3.len(), 1);
        assert_eq!(a3[0].severity, "critical");
    }
}
