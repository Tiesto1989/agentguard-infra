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
    let mut a = Vec::new();
    if monthly_cost_eur > budget_eur {
        a.push(Alert { rule: "cost".into(), severity: "critical".into(), message: "Cloud-Kosten über Budget".into(), value: format!("{:.2} € > {:.2} €", monthly_cost_eur, budget_eur) });
    }
    a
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
            gpus: vec![GpuInfo { vendor: "nvidia".into(), name: "G".into(), vram_mb: Some(10000), driver: None, source: "t".into() }],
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
}
