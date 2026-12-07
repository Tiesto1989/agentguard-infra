//! Report-Generierung: JSON / HTML / Markdown. Secrets werden maskiert (Filter).

use serde_json::Value;

pub fn scrub_secrets(text: &str) -> String {
    // Konservative Muster: typische API-Key-Formate maskieren.
    let mut out = text.to_string();
    for pattern in ["sk-", "AIza", "Bearer "] {
        while let Some(pos) = out.find(pattern) {
            let end = (pos + 24).min(out.len());
            let chunk = &out[pos..end];
            if chunk.len() > pattern.len() {
                out = format!("{}{}{}", &out[..pos], "[REDACTED]", &out[end..]);
            } else {
                break;
            }
        }
    }
    out
}

pub fn report_json(hw: &Value, providers: &[Value], benchmarks: &[Value]) -> String {
    let report = serde_json::json!({
        "product": "AgentGuard",
        "version": crate::VERSION,
        "generated_at_epoch": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs(),
        "hardware": hw,
        "providers": providers,
        "benchmarks": benchmarks,
        "note": "Theoretische Schätzungen (kind=theoretical) sind von gemessenen Werten (kind=measured) getrennt.",
    });
    scrub_secrets(&report.to_string())
}

pub fn report_markdown(hw: &Value, providers: &[Value], benchmarks: &[Value]) -> String {
    let mut md = format!("# AgentGuard Report — v{}\n\n", crate::VERSION);
    md.push_str("## Hardware\n");
    if let (Some(cpu), Some(ram)) = (hw.get("cpu"), hw.get("ram")) {
        md.push_str(&format!("- CPU: {} ({} cores)\n", cpu["model"].as_str().unwrap_or("?"), cpu["cores"].as_u64().unwrap_or(0)));
        md.push_str(&format!("- RAM: {} MB total / {} MB available\n", ram["total_mb"].as_u64().unwrap_or(0), ram["available_mb"].as_u64().unwrap_or(0)));
    }
    if let Some(gpus) = hw.get("gpus") {
        md.push_str("## GPUs\n");
        for g in gpus.as_array().unwrap_or(&vec![]) {
            md.push_str(&format!("- {} — {}{} MB VRAM\n", g["vendor"].as_str().unwrap_or("?"), g["name"].as_str().unwrap_or("?"), g["vram_mb"].as_u64().unwrap_or(0)));
        }
    }
    md.push_str("## Providers\n");
    for p in providers {
        let health = if p.get("health").is_none() {
            "n/a".to_string()
        } else if p["health"]["ok"].as_bool().unwrap_or(false) {
            "ok".to_string()
        } else {
            "failed".to_string()
        };
        md.push_str(&format!("- {}: {} (health: {})\n", p["name"].as_str().unwrap_or("?"), if p["status"]["found"].as_bool().unwrap_or(false) { "found" } else { "not found" }, health));
    }
    md.push_str("## Benchmarks (measured)\n");
    for b in benchmarks {
        md.push_str(&format!("- {} / {}: TTFT {} ms, decode {} tok/s\n", b["provider"].as_str().unwrap_or("?"), b["model"].as_str().unwrap_or("?"), b["ttft_ms"].as_f64().unwrap_or(0.0), b["decode_tps"].as_f64().unwrap_or(0.0)));
    }
    scrub_secrets(&md)
}

pub fn report_html(hw: &Value, providers: &[Value], benchmarks: &[Value]) -> String {
    let md = report_markdown(hw, providers, benchmarks);
    // Minimal-HTML: Markdown-Listen als <li>, Headings als h1/h2
    let mut html = String::from("<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>AgentGuard Report</title></head><body>");
    for line in md.lines() {
        if let Some(h) = line.strip_prefix("## ") {
            html.push_str(&format!("<h2>{h}</h2>"));
        } else if let Some(h) = line.strip_prefix("# ") {
            html.push_str(&format!("<h1>{h}</h1>"));
        } else if let Some(l) = line.strip_prefix("- ") {
            html.push_str(&format!("<li>{l}</li>"));
        }
    }
    html.push_str("</body></html>");
    scrub_secrets(&html)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_sections_present() {
        let hw = serde_json::json!({"cpu": {"model": "Test", "cores": 4}, "ram": {"total_mb": 1000, "available_mb": 500}, "gpus": [{"vendor": "nvidia", "name": "X", "vram_mb": 8000}]});
        let providers = vec![serde_json::json!({"name": "ollama", "status": {"found": true}, "health": {"ok": true}})];
        let benches = vec![serde_json::json!({"provider": "ollama", "model": "m", "ttft_ms": 100.0, "decode_tps": 20.0})];
        let md = report_markdown(&hw, &providers, &benches);
        assert!(md.contains("## Hardware") && md.contains("## Providers") && md.contains("## Benchmarks"));
        let html = report_html(&hw, &providers, &benches);
        assert!(html.contains("<h1>AgentGuard Report"));
        assert!(html.contains(&format!("v{}", crate::VERSION)));
        let json = report_json(&hw, &providers, &benches);
        assert!(json.contains("\"product\":\"AgentGuard\""));
    }

    #[test]
    fn secrets_are_scrubbed() {
        let hw = serde_json::json!({"cpu": {"model": "key sk-abcdef1234567890abcdef12", "cores": 4}, "ram": {"total_mb": 1, "available_mb": 1}, "gpus": []});
        let json = report_json(&hw, &[], &[]);
        assert!(!json.contains("sk-abcdef1234567890abcdef12"));
        assert!(json.contains("[REDACTED]"));
        let md = report_markdown(&hw, &[], &[]);
        assert!(!md.contains("sk-abcdef1234567890abcdef12"));
    }
}
