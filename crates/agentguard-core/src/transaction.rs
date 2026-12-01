//! Transaktions-Ablauf für Optimierungsänderungen:
//! Pre-Snapshot/Backup -> Vorher-Messung -> Änderung -> Nachher-Messung -> automatischer Rollback bei Regression.
//! Änderungen werden nur auf explizit übergebenen (Test-)Config-Dateien ausgeführt.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize)]
pub struct Transaction {
    pub id: String,
    pub config_path: String,
    pub snapshot_path: String,
    pub before_hash: String,
    pub after_hash: String,
    pub before_metric: Option<f64>,
    pub after_metric: Option<f64>,
    pub status: String, // snapshot | applied | verified | rolled_back
    pub rolled_back: bool,
    pub created_at_epoch: u64,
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
}
