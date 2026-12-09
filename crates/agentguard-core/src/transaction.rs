//! Transaktions-Ablauf für Optimierungsänderungen:
//! Pre-Snapshot/Backup -> Vorher-Messung -> Änderung -> Nachher-Messung -> automatischer Rollback bei Regression.
//! Änderungen werden nur auf explizit übergebenen (Test-)Config-Dateien ausgeführt.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Transaction {
    pub id: String,
    pub config_path: String,
    pub snapshot_path: String,
    pub before_hash: String,
    pub after_hash: String,
    pub before_metric: Option<f64>,
    pub after_metric: Option<f64>,
    pub status: String, // snapshot | applied | verified | rolled_back | not_applied
    pub rolled_back: bool,
    pub created_at_epoch: u64,
    /// Engine-Kontext für Tune-Audit-Einträge (z. B. "strata", "llama.cpp", "ollama").
    #[serde(default)]
    pub engine: Option<String>,
    /// Freiform-Notiz (JSON): beste Parameter, Restart-Zähler, Freigaben, Schritte.
    #[serde(default)]
    pub note: Option<String>,
}

/// Stabiler SHA-256-Hash eines Strings (für synthetische Tune-Audit-Einträge ohne Datei).
pub fn hash_str(s: &str) -> String {
    sha256_hex(s.as_bytes())
}

/// SHA-256 über den Dateiinhalt (B2-Fix: nach apply_change muss der
/// after_hash dem реально geschriebenen Profil entsprechen, sonst steht
/// before_hash == after_hash im Audit-Log und der Rollback-Pfad ist blind).
pub fn hash_file(path: &str) -> Result<String, String> {
    guard_path(path)?;
    let content = fs::read(path).map_err(|e| format!("cannot read file: {e}"))?;
    Ok(sha256_hex(&content))
}

/// Log-Eintrag by id aktualisieren (B1-Fix: der Snapshot wird sofort zu Lauf-
/// begin protokolliert — überlebt der Prozess einen Crash, bleibt die Tx
/// sichtbar). Existiert der id-Eintrag nicht, wird angehängt (wie append_log).
pub fn update_log(tx: &Transaction, log_path: &str) -> Result<(), String> {
    if let Some(parent) = std::path::Path::new(log_path).parent() {
        fs::create_dir_all(parent).map_err(|e| format!("cannot create log dir: {e}"))?;
    }
    guard_path(log_path)?;
    let mut list = load_log(log_path)?;
    if let Some(entry) = list.iter_mut().find(|e| e.id == tx.id) {
        *entry = tx.clone();
    } else {
        list.push(tx.clone());
    }
    let text = serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?;
    fs::write(log_path, text).map_err(|e| format!("cannot write log: {e}"))
}

/// Kanonischer Pfad des Transaktions-Logs: Env-Override `AGENTGUARD_TX`,
/// sonst `~/.local/state/agentguard/transactions.json` (CWD-unabhängig,
/// damit CLI und Server dieselbe Historie sehen).
pub fn default_log_path() -> String {
    if let Ok(p) = std::env::var("AGENTGUARD_TX") {
        return p;
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".into());
    format!("{home}/.local/state/agentguard/transactions.json")
}

/// Log lesen; fehlende/leere Datei -> leere Liste.
pub fn load_log(log_path: &str) -> Result<Vec<Transaction>, String> {
    match fs::read_to_string(log_path) {
        Ok(t) if t.trim().is_empty() => Ok(vec![]),
        Ok(t) => serde_json::from_str(&t).map_err(|e| format!("cannot parse log: {e}")),
        Err(_) => Ok(vec![]),
    }
}

/// Transaktion an das JSON-Array-Log anhängen (Ordner wird angelegt).
pub fn append_log(tx: &Transaction, log_path: &str) -> Result<(), String> {
    if let Some(parent) = std::path::Path::new(log_path).parent() {
        fs::create_dir_all(parent).map_err(|e| format!("cannot create log dir: {e}"))?;
    }
    guard_path(log_path)?;
    let mut list = load_log(log_path)?;
    list.push(tx.clone());
    let text = serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?;
    fs::write(log_path, text).map_err(|e| format!("cannot write log: {e}"))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn now_epoch() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

fn guard_path(path: &str) -> Result<(), String> {
    if path.contains("..") {
        return Err("path traversal blocked".into());
    }
    Ok(())
}

pub fn snapshot(config_path: &str, snap_dir: &str) -> Result<Transaction, String> {
    guard_path(config_path)?;
    let content = fs::read(config_path).map_err(|e| format!("cannot read config: {e}"))?;
    let id = format!("tx-{}", now_epoch());
    let snapshot_path = format!("{snap_dir}/{id}.snapshot");
    fs::create_dir_all(snap_dir).map_err(|e| e.to_string())?;
    fs::write(&snapshot_path, &content).map_err(|e| e.to_string())?;
    Ok(Transaction {
        id,
        config_path: config_path.to_string(),
        snapshot_path,
        before_hash: sha256_hex(&content),
        after_hash: sha256_hex(&content),
        before_metric: None,
        after_metric: None,
        status: "snapshot".into(),
        rolled_back: false,
        created_at_epoch: now_epoch(),
        engine: None,
        note: None,
    })
}

pub fn apply_change(tx: &mut Transaction, new_content: &str) -> Result<(), String> {
    guard_path(&tx.config_path)?;
    fs::write(&tx.config_path, new_content).map_err(|e| e.to_string())?;
    tx.after_hash = sha256_hex(new_content.as_bytes());
    tx.status = "applied".into();
    Ok(())
}

/// Wenn after < before * (1 - tolerance): automatischer Rollback auf den Snapshot.
pub fn verify_and_rollback(tx: &mut Transaction, before: f64, after: f64, tolerance: f64) -> Result<bool, String> {
    tx.before_metric = Some(before);
    tx.after_metric = Some(after);
    if after < before * (1.0 - tolerance) {
        let content = fs::read(&tx.snapshot_path).map_err(|e| format!("snapshot missing: {e}"))?;
        fs::write(&tx.config_path, &content).map_err(|e| e.to_string())?;
        tx.after_hash = sha256_hex(&content);
        tx.rolled_back = true;
        tx.status = "rolled_back".into();
        return Ok(true);
    }
    tx.status = "verified".into();
    Ok(false)
}

/// B1: Doctor-Befund — Live-Profil gegen den letzten geloggten Zustand,
/// verwaiste Snapshots (Snapshot ohne Tx-Eintrag = Crash-Rückstände, wie
/// tx-1796730716 am 08.12.) und Restore-Empfehlung. Rein lesend.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorReport {
    pub profile: String,
    pub live_hash: String,
    pub last_tx: Option<Transaction>,
    /// Live-Profil weicht vom letzten geloggten after_hash ab.
    pub dirty: bool,
    /// Snapshot-Dateien ohne passenden Tx-Eintrag (nur Dateiname).
    pub orphan_snapshots: Vec<String>,
    pub restore_hint: Option<String>,
}

fn short_hash(h: &str) -> String {
    h.chars().take(16).collect()
}

impl DoctorReport {
    /// Menschlich lesbare Zusammenfassung (Deutsch, CLI-Ausgabe).
    pub fn render(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("Profil:            {}\n", self.profile));
        out.push_str(&format!("Live-Hash:         {}\n", short_hash(&self.live_hash)));
        match &self.last_tx {
            Some(t) => out.push_str(&format!("Letzte Tx:         {} (status={}, nach {})\n", t.id, t.status, short_hash(&t.after_hash))),
            None => out.push_str("Letzte Tx:         keine (Log leer)\n"),
        }
        if self.dirty {
            out.push_str("STATUS:            DIRTY — live Profil weicht vom letzten geloggten Zustand ab (Crash-Rückstände möglich)\n");
        } else {
            out.push_str("STATUS:            sauber — live Profil entspricht dem letzten geloggten Zustand\n");
        }
        if self.orphan_snapshots.is_empty() {
            out.push_str("Verwaiste Snapshots: keine\n");
        } else {
            out.push_str(&format!("Verwaiste Snapshots: {}\n", self.orphan_snapshots.join(", ")));
            out.push_str("  (Snapshot ohne Tx-Eintrag = ein Lauf wurde unterbrochen, Profil evtl. unsauber)\n");
        }
        if let Some(hint) = &self.restore_hint {
            out.push_str(&format!("Restore-Empfehlung: {hint}\n"));
        }
        out
    }
}

/// Doctor-Lauf: Profil-Hash vs. letzte Tx, Orphan-Snapshots im
/// `<profil-dir>/.agentguard-tx/`, Restore-Hinweis (.agentguard-bak bevorzugt,
/// sonst der Snapshot der letzten Tx). Side-effect-frei.
pub fn doctor(profile_path: &str, log_path: &str) -> Result<DoctorReport, String> {
    let live_hash = hash_file(profile_path)?;
    let log = load_log(log_path)?;
    let last_tx = log.iter().max_by_key(|t| t.created_at_epoch).cloned();
    let dirty = match &last_tx {
        Some(t) => t.after_hash != live_hash,
        // Kein Log: nichts zu vergleichen (frisches System) — nicht dirty.
        None => false,
    };
    let mut orphan_snapshots = Vec::new();
    // Konvention aus snapshot(): Sidecar-Dir "{profil}.agentguard-tx"
    // (NICHT "<profil-dir>/.agentguard-tx" — live verifiziert am 08.12.).
    let tx_dir = std::path::PathBuf::from(format!("{profile_path}.agentguard-tx"));
    if let Ok(entries) = fs::read_dir(&tx_dir) {
        let known: std::collections::HashSet<&str> = log.iter().map(|t| t.id.as_str()).collect();
        let mut snaps: Vec<String> = entries
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.ends_with(".snapshot"))
            .filter(|n| !known.contains(n.trim_end_matches(".snapshot")))
            .collect();
        snaps.sort();
        orphan_snapshots = snaps;
    }
    // Restore-Hinweis NUR bei dirty (Profil weicht ab). Ein verwaister
    // Snapshot allein ist nur ein Rückstand — kein Restore nötig, und ein
    // blinder `cp bak` könnte den sauberen Live-Stand überschreiben.
    let mut restore_hint: Option<String> = None;
    if dirty {
        let bak = format!("{profile_path}.agentguard-bak");
        if std::path::Path::new(&bak).exists() {
            restore_hint = Some(format!("cp {bak} {profile_path} && sudo systemctl restart strata.service"));
        } else if let Some(t) = &last_tx {
            restore_hint = Some(format!("cp {} {profile_path} && sudo systemctl restart strata.service", t.snapshot_path));
        }
    }
    Ok(DoctorReport {
        profile: profile_path.to_string(),
        live_hash,
        last_tx,
        dirty,
        orphan_snapshots,
        restore_hint,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_apply_rollback_roundtrip() {
        let dir = format!("{}/ag-tx-test", std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".into()));
        let _ = fs::create_dir_all(&dir);
        let cfg = format!("{dir}/config.json");
        fs::write(&cfg, "{\"speed\":20}").unwrap();
        let mut tx = snapshot(&cfg, &dir).unwrap();
        assert_eq!(tx.status, "snapshot");
        apply_change(&mut tx, "{\"speed\":60}").unwrap();
        assert_eq!(tx.status, "applied");
        assert_ne!(tx.before_hash, tx.after_hash);
        // Regression: after (10) < before (50) -> rollback
        let rolled = verify_and_rollback(&mut tx, 50.0, 10.0, 0.2).unwrap();
        assert!(rolled);
        assert_eq!(tx.status, "rolled_back");
        let restored = fs::read_to_string(&cfg).unwrap();
        assert_eq!(restored, "{\"speed\":20}");
        assert_eq!(tx.after_hash, tx.before_hash);
    }

    #[test]
    fn improvement_is_verified_not_rolled_back() {
        let dir = format!("{}/ag-tx-test2", std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".into()));
        let _ = fs::create_dir_all(&dir);
        let cfg = format!("{dir}/config.json");
        fs::write(&cfg, "{\"speed\":60}").unwrap();
        let mut tx = snapshot(&cfg, &dir).unwrap();
        apply_change(&mut tx, "{\"speed\":20}").unwrap();
        let rolled = verify_and_rollback(&mut tx, 10.0, 50.0, 0.2).unwrap();
        assert!(!rolled);
        assert_eq!(tx.status, "verified");
    }

    #[test]
    fn path_traversal_is_blocked() {
        let r = snapshot("/etc/passwd", "/tmp/../snap");
        assert!(r.is_err());
    }

    #[test]
    fn append_log_roundtrip_with_tune_fields() {
        let dir = format!("{}/ag-tx-log-test", std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".into()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let log = format!("{dir}/nested/transactions.json");
        let cfg = format!("{dir}/config.json");
        fs::write(&cfg, "{\"a\":1}").unwrap();
        let mut tx = snapshot(&cfg, &dir).unwrap();
        tx.engine = Some("strata".into());
        tx.note = Some("{\"restarts\":3}".into());
        assert!(append_log(&tx, &log).is_ok());
        let mut tx2 = tx.clone();
        tx2.id = "tx-2".into();
        assert!(append_log(&tx2, &log).is_ok());
        let loaded = load_log(&log).unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].engine.as_deref(), Some("strata"));
        assert_eq!(loaded[1].id, "tx-2");
        // Alte Logs ohne neue Felder bleiben lesbar (serde-default).
        let old = format!("{dir}/old.json");
        fs::write(&old, "[{\"id\":\"tx-old\",\"config_path\":\"/x\",\"snapshot_path\":\"/y\",\"before_hash\":\"a\",\"after_hash\":\"b\",\"before_metric\":null,\"after_metric\":null,\"status\":\"verified\",\"rolled_back\":false,\"created_at_epoch\":1}]").unwrap();
        let legacy = load_log(&old).unwrap();
        assert_eq!(legacy.len(), 1);
        assert_eq!(legacy[0].engine, None);
    }

    #[test]
    fn hash_str_is_stable_and_distinct() {
        assert_eq!(hash_str("abc"), hash_str("abc"));
        assert_ne!(hash_str("abc"), hash_str("abd"));
        assert_eq!(hash_str("abc").len(), 64);
    }

    #[test]
    fn hash_file_matches_content_and_blocks_traversal() {
        let dir = format!("{}/ag-tx-hash-test", std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".into()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let f = format!("{dir}/a.json");
        fs::write(&f, "{\"x\":1}").unwrap();
        assert_eq!(hash_file(&f).unwrap(), hash_str("{\"x\":1}"));
        fs::write(&f, "{\"x\":2}").unwrap();
        assert_ne!(hash_file(&f).unwrap(), hash_str("{\"x\":1}"));
        assert!(hash_file("/etc/../etc/../nonexistent-ag").is_err());
        assert!(hash_file(&format!("{dir}/../escape")).is_err());
    }

    #[test]
    fn update_log_replaces_by_id_and_appends_unknown() {
        let dir = format!("{}/ag-tx-update-test", std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".into()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let log = format!("{dir}/transactions.json");
        let cfg = format!("{dir}/config.json");
        fs::write(&cfg, "{\"a\":1}").unwrap();
        let mut tx = snapshot(&cfg, &dir).unwrap();
        // Früher Eintrag (Launch): Status snapshot, keine Metriken.
        update_log(&tx, &log).unwrap();
        // Später Eintrag ( Ende): gleicher id -> replacement, keine Duplikate.
        tx.status = "verified".into();
        tx.after_hash = "deadbeef".into();
        tx.after_metric = Some(99.0);
        update_log(&tx, &log).unwrap();
        let list = load_log(&log).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].status, "verified");
        assert_eq!(list[0].after_hash, "deadbeef");
        // Unbekannte id -> anhängen.
        let mut tx2 = tx.clone();
        tx2.id = "tx-andere".into();
        update_log(&tx2, &log).unwrap();
        assert_eq!(load_log(&log).unwrap().len(), 2);
    }

    /// Akzeptkriterium AG-TX: nach einem Apply (Profil neu geschrieben wie in
    /// tune_strata) muss before_hash != after_hash sein — Regressionsschutz
    /// für den Blind-Fehler tx-1796726014 (before==after 4d1655da…).
    #[test]
    fn tune_style_rewrite_changes_hash_and_log_keeps_it() {
        let dir = format!("{}/ag-tx-b2-test", std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".into()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let cfg = format!("{dir}/profile.json");
        fs::write(&cfg, "{\"args\":[\"--kv\",\"int8\",\"--spec\",\"2\"]}").unwrap();
        let mut tx = snapshot(&cfg, &dir).unwrap();
        // Umschreiben wie write_args: JSON parsen, args ersetzen, zurückschreiben.
        let mut root: serde_json::Value = serde_json::from_str(&fs::read_to_string(&cfg).unwrap()).unwrap();
        root["args"] = serde_json::json!(["--kv", "q4_0", "--spec", "8"]);
        fs::write(&cfg, serde_json::to_string(&root).unwrap()).unwrap();
        tx.after_hash = hash_file(&cfg).unwrap();
        tx.status = "applied".into();
        assert_ne!(tx.before_hash, tx.after_hash, "B2-Regression: after_hash bleibt blind");
        assert_eq!(tx.after_hash, hash_file(&cfg).unwrap());
        let log = format!("{dir}/transactions.json");
        update_log(&tx, &log).unwrap();
        let list = load_log(&log).unwrap();
        assert_ne!(list[0].before_hash, list[0].after_hash);
    }

    /// Akzeptkriterium AG-TX: Doctor erkennt einen verwaisten Snapshot
    /// (synthetisch, wie tx-1796730716 am 08.12.) + dirty Profil + Restore-Hinweis.
    #[test]
    fn doctor_detects_orphan_snapshot_and_dirty_profile() {
        let dir = format!("{}/ag-tx-doctor-test", std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".into()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let cfg = format!("{dir}/profile.json");
        let tx_dir = format!("{cfg}.agentguard-tx");
        fs::create_dir_all(&tx_dir).unwrap();
        let log = format!("{dir}/transactions.json");
        // Zustand 1 (geloggt, verifiziert): int8/spec 2 -> q4_0/spec 8.
        fs::write(&cfg, "{\"args\":[\"--kv\",\"int8\",\"--spec\",\"2\"]}").unwrap();
        let h1 = hash_file(&cfg).unwrap();
        fs::write(&cfg, "{\"args\":[\"--kv\",\"q4_0\",\"--spec\",\"8\"]}").unwrap();
        let h2 = hash_file(&cfg).unwrap();
        let tx1 = Transaction {
            id: "tx-1".into(), config_path: cfg.clone(),
            snapshot_path: format!("{tx_dir}/tx-1.snapshot"),
            before_hash: h1, after_hash: h2,
            before_metric: Some(66.0), after_metric: Some(80.0),
            status: "verified".into(), rolled_back: false,
            created_at_epoch: 100, engine: Some("strata".into()), note: None,
        };
        update_log(&tx1, &log).unwrap();
        // Verwaister Snapshot ohne Log-Eintrag (Crash-Rückstand).
        fs::write(format!("{tx_dir}/tx-2.snapshot"), "{\"args\":[\"--spec\",\"6\"]}").unwrap();
        // Live-Profil weicht jetzt ab (dritter Zustand) -> dirty.
        fs::write(&cfg, "{\"args\":[\"--kv\",\"fp16\",\"--spec\",\"8\"]}").unwrap();
        let rep = doctor(&cfg, &log).unwrap();
        assert!(rep.dirty, "Profil != letzter after_hash muss dirty sein");
        assert_eq!(rep.orphan_snapshots, vec!["tx-2.snapshot".to_string()]);
        // Ohne .agentguard-bak: Hinweis zeigt auf den Snapshot der letzten Tx.
        let hint = rep.restore_hint.clone().unwrap_or_default();
        assert!(hint.contains(&tx1.snapshot_path), "Hinweis: {hint}");
        // Mit .agentguard-bak: Bak gewinnt als Restore-Quelle.
        fs::write(format!("{cfg}.agentguard-bak"), "{\"args\":[\"--kv\",\"int8\",\"--spec\",\"2\"]}").unwrap();
        let rep2 = doctor(&cfg, &log).unwrap();
        assert!(rep2.restore_hint.as_deref().unwrap().contains(".agentguard-bak"));
        // Sauberer Fall: Profil == letzter after_hash, keine Orphans, kein Hinweis.
        fs::write(&cfg, "{\"args\":[\"--kv\",\"q4_0\",\"--spec\",\"8\"]}").unwrap();
        fs::remove_file(format!("{tx_dir}/tx-2.snapshot")).unwrap();
        let rep3 = doctor(&cfg, &log).unwrap();
        assert!(!rep3.dirty);
        assert!(rep3.orphan_snapshots.is_empty());
        assert!(rep3.restore_hint.is_none());
        // render() erwähnt den Status in Deutsch.
        assert!(rep3.render().contains("sauber"));
    }
}
