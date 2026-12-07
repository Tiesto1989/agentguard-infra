//! Kostenmodell: lokale Inferenz vs. Cloud-API — ehrliche Beträge statt Schätzungs-Gefühls.
//!
//! Alle Preise sind THEORETISCH und per Env überschreibbar:
//!   AGENTGUARD_EUR_KWH  — Strompreis €/kWh (Default 0.30, DE-Haushalt 2026)
//!   AGENTGUARD_HW_W     — Systemleistung unter Last in Watt (Default 250)
//! Gemessen werden kann nur, was der Nutzer misst (Benchmark-Historie);
//! Stromverbrauch wird hier aus Leistung×Zeit MODELLIERT (basis="theoretical").

use serde::{Deserialize, Serialize};

pub const DEFAULT_EUR_KWH: f64 = 0.30;
pub const DEFAULT_HW_W: f64 = 250.0; // System unter Volllast (CPU+GPU+Rest)

fn env_f64(key: &str, default: f64) -> f64 {
    std::env::var(key).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CostProfile {
    pub eur_per_kwh: f64,
    pub watts_under_load: f64,
    pub hours_per_day: f64,
    pub hardware_price_eur: f64,
    pub amortization_months: f64,
    pub basis: String,
}

impl Default for CostProfile {
    fn default() -> Self {
        Self {
            eur_per_kwh: env_f64("AGENTGUARD_EUR_KWH", DEFAULT_EUR_KWH),
            watts_under_load: env_f64("AGENTGUARD_HW_W", DEFAULT_HW_W),
            hours_per_day: env_f64("AGENTGUARD_HOURS", 4.0),
            hardware_price_eur: env_f64("AGENTGUARD_HW_PRICE", 0.0),
            amortization_months: env_f64("AGENTGUARD_AMORT_MONTHS", 36.0),
            basis: "theoretical (Modell: Leistung×Zeit; Env-Überschreibung möglich)".into(),
        }
    }
}

/// Stromkosten pro Monat (€) = Watt×Stunden×Tage → kWh × Preis.
pub fn monthly_electricity(p: &CostProfile) -> f64 {
    let kwh_month = p.watts_under_load / 1000.0 * p.hours_per_day * 30.4;
    kwh_month * p.eur_per_kwh
}

/// Amortisation pro Monat (€), 0 wenn kein Hardware-Preis gesetzt.
pub fn monthly_amortization(p: &CostProfile) -> f64 {
    if p.amortization_months <= 0.0 { return 0.0; }
    p.hardware_price_eur / p.amortization_months
}

/// Gesamtkosten lokale Inferenz pro Monat (€).
pub fn monthly_total(p: &CostProfile) -> f64 {
    monthly_electricity(p) + monthly_amortization(p)
}

/// Kosten pro 1 Mio. Tokens (€) bei gegebener Decode-Rate.
/// tokens/h = tps × 3600; Energie pro Token = Watt / tokens_per_s [Wh];
/// Kosten = Energie × Preis. Gilt für den DECIDE-Teil; Prefill/TTFT werden
/// konservativ als Anteil der Laststunde mitgezählt (volle Watt).
pub fn cost_per_million_tokens(p: &CostProfile, decode_tps: f64) -> f64 {
    if decode_tps <= 0.0 { return f64::INFINITY; }
    let tokens_per_month = decode_tps * 3600.0 * p.hours_per_day * 30.4;
    let kwh_month = p.watts_under_load / 1000.0 * p.hours_per_day * 30.4;
    (kwh_month * p.eur_per_kwh) / (tokens_per_month / 1e6)
}

/// Break-even: ab welcher monatlichen Cloud-Ausgabe lohnt lokale Inferenz?
/// Liefert den Punkt, an dem cloud_price_per_mio == local_cost_per_mio (nichts zu tun),
/// plus praktische Kennzahl: bei X Mio Tokens/Monatspend spart lokal Y €.
#[derive(Debug, Clone, Serialize)]
pub struct CloudVerdict {
    pub local_cost_per_mio: f64,
    pub cloud_price_per_mio: f64,
    pub savings_per_mio: f64, // positiv = lokal günstiger
    pub breakeven_mio_tokens_month: f64, // Cloud-Spend, ab dem lokal billiger ist (unendlich wenn lokal teurer)
    pub basis: String,
}

pub fn compare_with_cloud(p: &CostProfile, decode_tps: f64, cloud_price_per_mio: f64) -> CloudVerdict {
    let local = cost_per_million_tokens(p, decode_tps);
    let savings = cloud_price_per_mio - local;
    let breakeven = if savings > 0.0 && p.hours_per_day > 0.0 {
        // Lokale Fixkosten (Strom/Monat) / Ersparnis pro Mio
        (monthly_electricity(p)) / (savings / 1e6) / 1e6 // Mio Tokens/Monat
    } else {
        f64::INFINITY
    };
    CloudVerdict {
        local_cost_per_mio: local,
        cloud_price_per_mio,
        savings_per_mio: savings,
        breakeven_mio_tokens_month: breakeven,
        basis: "theoretical (Strommodell + von Nutzer genannte Cloud-Preise)".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile() -> CostProfile {
        CostProfile {
            eur_per_kwh: 0.30, watts_under_load: 250.0, hours_per_day: 4.0,
            hardware_price_eur: 900.0, amortization_months: 36.0,
            basis: "test".into(),
        }
    }

    #[test]
    fn electricity_math() {
        let p = profile();
        // 250W × 4h × 30.4 = 30400 Wh = 30.4 kWh × 0.30 = 9.12 €
        assert!((monthly_electricity(&p) - 9.12).abs() < 0.01);
    }

    #[test]
    fn amortization_math() {
        let p = profile();
        assert!((monthly_amortization(&p) - 25.0).abs() < 0.001);
        assert!((monthly_total(&p) - 34.12).abs() < 0.01);
    }

    #[test]
    fn cost_per_mio_monotonic_in_tps() {
        let p = profile();
        let c10 = cost_per_million_tokens(&p, 10.0);
        let c50 = cost_per_million_tokens(&p, 50.0);
        assert!(c50 < c10, "höhere tps muss günstigere Kosten pro Mio ergeben");
        assert!(cost_per_million_tokens(&p, 0.0).is_infinite());
    }

    #[test]
    fn cost_per_mio_realistic_magnitude() {
        let p = profile();
        // 250W, 4h/Tag, 30 €/Mio kWh, 50 tok/s:
        // 30.4 kWh/Monat ≈ 9.12 €; Tokens/Monat = 50×3600×4×30.4 ≈ 21.9 Mio
        // → ≈ 0.42 €/Mio. Größenordnung plausibel (Cloud liegt bei 0.1-10 €).
        let c = cost_per_million_tokens(&p, 50.0);
        assert!(c > 0.05 && c < 5.0, "unrealistische Größenordnung: {}", c);
    }

    #[test]
    fn cloud_verdict_direction() {
        let p = profile();
        let cheap_cloud = compare_with_cloud(&p, 50.0, 0.05);
        assert!(cheap_cloud.savings_per_mio < 0.0, "bei billigem Cloud-Angebot ist lokal teurer");
        let expensive_cloud = compare_with_cloud(&p, 50.0, 15.0);
        assert!(expensive_cloud.savings_per_mio > 0.0);
        assert!(expensive_cloud.breakeven_mio_tokens_month.is_finite());
    }

    #[test]
    fn zero_amortization_when_no_price() {
        let mut p = profile();
        p.hardware_price_eur = 0.0;
        assert_eq!(monthly_amortization(&p), 0.0);
    }
}
