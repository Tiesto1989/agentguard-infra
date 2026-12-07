//! Optimierungs-Pipeline: Analyze -> Recommend -> Manual Approval -> Controlled Auto -> Continuous Monitor.
//! Jede Empfehlung enthält: Ist-Zustand, Engpass, Maßnahme, erwarteter Effekt, Risiko, Messmethode, Rollback-Plan.
//! Grundlage jeder Empfehlung ist entweder gemessen oder explizit als theoretisch markiert.

use crate::hardware::HardwareInventory;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Recommendation {
    pub id: String,
    pub stage: String, // analyze | recommend | approval | controlled_auto | monitor
    pub area: String,
    pub current_state: String,
    pub bottleneck: String,
    pub action: String,
    pub expected_effect: String,
    pub risk: String,
    pub measurement: String,
    pub rollback: String,
    pub basis: String, // "measured" | "theoretical"
    pub status: String, // proposed | approved | applied | rolled_back
    /// Beweise: konkrete Messwerte/Scan-Fakten, die diese Empfehlung tragen.
    #[serde(default)]
    pub evidence: Vec<String>,
}

/// Regelbasierte Analyse der Hardware + optional letzter Benchmark-Werte.
pub fn analyze(hw: &HardwareInventory, last_decode_tps: Option<f64>) -> Vec<Recommendation> {
    let mut recs = Vec::new();
    let total_vram: u64 = hw.gpus.iter().filter_map(|g| g.vram_mb).sum();

    if total_vram > 0 && total_vram < 20_000 {
        recs.push(Recommendation {
            id: "rec-vram-quant".into(),
            stage: "recommend".into(),
            area: "VRAM".into(),
            current_state: format!("Gesamt-VRAM {} MB — reicht für 7B Q4, aber nicht für FP16-7B + großes Kontextfenster", total_vram),
            bottleneck: "KV-Cache + Gewichte konkurrieren um begrenzte VRAM".into(),
            action: "Quantisierung Q4_K_M statt FP16 verwenden".into(),
            expected_effect: "Gewichte ~2.5x kleiner; mehr VRAM für KV-Cache verfügbar (theoretische Kalkulation des Kalkulators)".into(),
            risk: "Qualitätsverlust bei Q4 gegenüber FP16".into(),
            measurement: "Benchmark: Decode tok/s + Peak VRAM vor/nach Umstellung".into(),
            rollback: "FP16-Config aus Snapshot wiederherstellen".into(),
            basis: "theoretical".into(),
            status: "proposed".into(),
            evidence: vec![
                format!("Hardware-Scan: {} GPUs, Gesamt-VRAM {} MB (Schwelle 20000 MB)", hw.gpus.len(), total_vram),
                format!("RAM verfügbar: {} MB", hw.ram.available_mb),
            ],
        });
    }

    // --- Topologie-Regeln: "beide zusammen testen — aber mit Einzelkarten-Tempo rechnen" ---
    if hw.gpus.len() >= 2 {
        // 1) Passt ein Katalog-Modell auf die größte Einzelkarte, dann ist ein
        //    Layer-Split dafür sinnlos (Split ist Enablement, kein Speedup).
        let ranked = crate::catalog::rank_models(hw, None, 8192, "balanced", 5);
        let fits_single: Vec<String> = ranked
            .iter().filter(|f| f.fits_gpu)
            .map(|f| f.model.clone())
            .collect();
        if !fits_single.is_empty() {
            recs.push(Recommendation {
                id: "rec-topo-single-gpu".into(),
                stage: "recommend".into(),
                area: "Multi-GPU-Topologie".into(),
                current_state: format!("{} GPUs erkannt — auf die größte Einzelkarte passt: {}", hw.gpus.len(), fits_single.join(", ")),
                bottleneck: "Layer-Split über PCIe ist i. d. R. langsamer als Inferenz auf der schnellsten Einzelkarte (Transfer pro Layer)".into(),
                action: "Für Modelle, die auf die größte Einzelkarte passen, KEINEN Split nutzen; Split nur für größere Modelle — und gegen Single-GPU messen".into(),
                expected_effect: "Vermeidung unnötiger Split-Overheads; reproduzierbare Single-GPU-Latenz".into(),
                risk: "keines — reine Konfigurationsempfehlung, nichts wird automatisch angewendet".into(),
                measurement: "'agentguard bench': decode_tps Single-GPU vs. Split (identischer Prompt)".into(),
                rollback: "Split-Config behalten, falls der Messlauf Split als schneller zeigt".into(),
                basis: "theoretical".into(),
                status: "proposed".into(),
                evidence: vec![
                    format!("Hardware-Scan: {} GPUs erkannt", hw.gpus.len()),
                    format!("Katalog-Fit (theoretisch) auf größte Einzelkarte: {}", fits_single.join(", ")),
                ],
            });
        }
        // 2) Weak-Link-Regel: PCIe < 10 GB/s → Split-Warnung für diese Karte
        for (i, g) in hw.gpus.iter().enumerate() {
            if let (Some(gen), Some(w)) = (g.pcie_gen_max, g.pcie_width) {
                if let Some(bw) = crate::hardware::pcie_bw_gbs(Some(gen), Some(w)) {
                    if bw < 10.0 {
                        recs.push(Recommendation {
                            id: format!("rec-topo-weak-link-{}", i),
                            stage: "recommend".into(),
                            area: "Multi-GPU-Topologie".into(),
                            current_state: format!("GPU '{}' nur mit PCIe {} x{} (~{:.1} GB/s)", g.name, gen, w, bw),
                            bottleneck: "Schwacher Link — Layer-Transfers über diese Karte bremsen jeden Split".into(),
                            action: "Diese Karte nicht als Split-Ziel verwenden; als Einzelkarte oder für Offload-KV nutzen".into(),
                            expected_effect: "Kein Split-Penalty durch den langsamen Link".into(),
                            risk: "keines — Diagnose-Empfehlung".into(),
                            measurement: "'agentguard bench' decode_tps bei Split über diese Karte".into(),
                            rollback: "n/a".into(),
                            basis: "theoretical".into(),
                            status: "proposed".into(),
                            evidence: vec![
                                format!("Scan: PCIe {} x{} → {:.1} GB/s (Schwelle 10.0 GB/s)", gen, w, bw),
                                format!("GPU '{}' (Quelle: {})", g.name, g.source),
                            ],
                        });
                    }
                }
            }
        }
    }

    if hw.ram.available_mb < 2_000 {
        recs.push(Recommendation {
            id: "rec-ram-low".into(),
            stage: "recommend".into(),
            area: "RAM".into(),
            current_state: format!("Nur {} MB RAM verfügbar", hw.ram.available_mb),
            bottleneck: "System-RAM für Offload/OS zu knapp".into(),
            action: "Offload-Layer reduzieren oder ungenutzte Prozesse beenden".into(),
            expected_effect: "Stabilerer Betrieb, weniger Swap".into(),
            risk: "Prozess-Beendigungen nur nach expliziter Freigabe (Read-Only-Prinzip)".into(),
            measurement: "Peak RAM im Benchmark vor/nach".into(),
            rollback: "Snapshot der Config wiederherstellen".into(),
            basis: "measured".into(),
            status: "proposed".into(),
            evidence: vec![
                format!("Hardware-Scan: RAM verfügbar {} MB (Schwelle 2000 MB)", hw.ram.available_mb),
                format!("RAM gesamt: {} MB", hw.ram.total_mb),
            ],
        });
    }

    if let Some(tps) = last_decode_tps {
        if tps < 10.0 {
            recs.push(Recommendation {
                id: "rec-slow-decode".into(),
                stage: "recommend".into(),
                area: "Throughput".into(),
                current_state: format!("Gemessene Decode-Rate: {:.1} tok/s", tps),
                bottleneck: "Decode unter 10 tok/s — Modell zu groß oder Schichtzuordnung ungünstig".into(),
                action: "Kleineres Modell oder geringere Quantisierung testen".into(),
                expected_effect: "Höhere Decode-Rate".into(),
                risk: "Qualitätsverlust".into(),
                measurement: "Benchmark-Engine (identischer Prompt, max_output 200)".into(),
                rollback: "Vorherige Modell-Config aus Snapshot".into(),
                basis: "measured".into(),
                status: "proposed".into(),
            evidence: vec![format!("Benchmark-Historie: gemessene Decode-Rate {:.1} tok/s (Schwelle 10 tok/s)", tps)],
            });
        }
    }

    for g in &hw.gpus {
        if g.vram_mb.is_none() && g.vendor == "nvidia" {
            recs.push(Recommendation {
                id: format!("rec-gpu-unknown-{}", g.name),
                stage: "recommend".into(),
                area: "GPU".into(),
                current_state: format!("GPU '{}' erkannt, aber VRAM nicht bestimmbar", g.name),
                bottleneck: "nvidia-smi/Treiber nicht erreichbar — Monitoring blind".into(),
                action: "nvidia-smi-Verfügbarkeit prüfen (nur Diagnose, keine Treiberänderung)".into(),
                expected_effect: "VRAM-Monitoring möglich".into(),
                risk: "keine — rein diagnostisch".into(),
                measurement: "hardware-scan VRAM-Feld".into(),
                rollback: "nicht nötig".into(),
                basis: "measured".into(),
                status: "proposed".into(),
            evidence: vec![format!("Hardware-Scan: GPU '{}' lieferte kein VRAM (Quelle: {})", g.name, g.source)],
            });
        }
    }

    recs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::{CpuInfo, RamInfo, GpuInfo, DiskInfo, OsInfo, HardwareInventory};

    fn hw(ram_avail: u64, vram: Option<u64>) -> HardwareInventory {
        HardwareInventory {
            cpu: CpuInfo { model: "test".into(), vendor: "x".into(), cores: 4, arch: "x86_64".into() },
            ram: RamInfo { total_mb: 32000, available_mb: ram_avail },
            gpus: vec![GpuInfo { vendor: "nvidia".into(), name: "Test GPU".into(), vram_mb: vram, driver: None, source: "test".into(), ..Default::default() }],
            disks: vec![DiskInfo { device: "sda".into(), size_mb: 500000 }],
            os: OsInfo { kernel: "6.0".into(), distro: "Test".into() },
            scanned_at_epoch: 0,
            read_only: true,
        }
    }

    #[test]
    fn recommends_quantization_on_low_vram() {
        let recs = analyze(&hw(10000, Some(10000)), None);
        assert!(recs.iter().any(|r| r.id == "rec-vram-quant" && r.basis == "theoretical" && !r.rollback.is_empty()));
    }

    #[test]
    fn no_vram_recommendation_on_big_gpu() {
        let recs = analyze(&hw(10000, Some(24000)), None);
        assert!(!recs.iter().any(|r| r.id == "rec-vram-quant"));
    }

    #[test]
    fn slow_decode_is_measured_based() {
        let recs = analyze(&hw(10000, Some(24000)), Some(5.0));
        let r = recs.iter().find(|r| r.id == "rec-slow-decode").unwrap();
        assert_eq!(r.basis, "measured");
        assert!(r.current_state.contains("5.0"));
    }

    #[test]
    fn every_recommendation_has_full_fields() {
        for r in analyze(&hw(1000, Some(6000)), Some(3.0)) {
            assert!(!r.current_state.is_empty() && !r.bottleneck.is_empty() && !r.action.is_empty() && !r.expected_effect.is_empty() && !r.risk.is_empty() && !r.measurement.is_empty() && !r.rollback.is_empty());
        }
    }

    #[test]
    fn every_recommendation_carries_evidence() {
        // Wunschliste #1: Beweise statt Behauptungen — jede Empfehlung nennt Messwerte/Scan-Fakten
        let recs = analyze(&hw(1000, Some(6000)), Some(3.0));
        assert!(!recs.is_empty());
        for r in &recs {
            assert!(!r.evidence.is_empty(), "{} ohne evidence", r.id);
            assert!(r.evidence.iter().any(|e| !e.is_empty()));
        }
    }

    fn hw_multi(gpus: Vec<GpuInfo>) -> HardwareInventory {
        HardwareInventory {
            cpu: CpuInfo { model: "test".into(), vendor: "x".into(), cores: 4, arch: "x86_64".into() },
            ram: RamInfo { total_mb: 32000, available_mb: 16000 },
            gpus,
            disks: vec![DiskInfo { device: "sda".into(), size_mb: 500000 }],
            os: OsInfo { kernel: "6.0".into(), distro: "Test".into() },
            scanned_at_epoch: 0,
            read_only: true,
        }
    }

    #[test]
    fn topology_warns_split_when_single_gpu_fits() {
        let h = hw_multi(vec![
            GpuInfo { vendor: "nvidia".into(), name: "NVIDIA GeForce RTX 3090".into(), vram_mb: Some(24576), driver: None, source: "test".into(), ..Default::default() },
            GpuInfo { vendor: "nvidia".into(), name: "NVIDIA GeForce RTX 3080".into(), vram_mb: Some(10240), driver: None, source: "test".into(), ..Default::default() },
        ]);
        let recs = analyze(&h, None);
        let r = recs.iter().find(|r| r.id == "rec-topo-single-gpu").expect("topo-single-gpu-Regel fehlte");
        assert!(r.evidence.iter().any(|e| e.contains("2 GPUs")));
    }

    #[test]
    fn topology_weak_link_warning_for_narrow_pcie() {
        // User-Szenario: 3080 (Gen4 x16) + 2060 (Gen3 x4)
        let h = hw_multi(vec![
            GpuInfo { vendor: "nvidia".into(), name: "NVIDIA GeForce RTX 3080".into(), vram_mb: Some(10240), driver: None, source: "test".into(), pcie_gen_max: Some(4), pcie_width: Some(16), ..Default::default() },
            GpuInfo { vendor: "nvidia".into(), name: "NVIDIA GeForce RTX 2060".into(), vram_mb: Some(6144), driver: None, source: "test".into(), pcie_gen_max: Some(3), pcie_width: Some(4), ..Default::default() },
        ]);
        let recs = analyze(&h, None);
        let wl = recs.iter().find(|r| r.id.starts_with("rec-topo-weak-link"))
            .expect("Weak-Link-Warnung für Gen3 x4 fehlte");
        assert!(wl.evidence.iter().any(|e| e.contains("3.9")), "Bandbreiten-Nachweis fehlt: {:?}", wl.evidence);
    }

    #[test]
    fn topology_no_weak_link_on_healthy_links() {
        let h = hw_multi(vec![
            GpuInfo { vendor: "nvidia".into(), name: "RTX 4090".into(), vram_mb: Some(24576), driver: None, source: "test".into(), pcie_gen_max: Some(4), pcie_width: Some(16), ..Default::default() },
            GpuInfo { vendor: "nvidia".into(), name: "RTX 3090".into(), vram_mb: Some(24576), driver: None, source: "test".into(), pcie_gen_max: Some(4), pcie_width: Some(16), ..Default::default() },
        ]);
        let recs = analyze(&h, None);
        assert!(!recs.iter().any(|r| r.id.starts_with("rec-topo-weak-link")));
    }
}
