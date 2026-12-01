//! SQLite-Historie für Benchmark-Runs.

use crate::benchmark::BenchmarkRun;
use sqlx::{Row, SqlitePool, sqlite::{SqliteConnectOptions, SqlitePoolOptions}};
use std::str::FromStr;

pub async fn init_history(path: &str) -> Result<SqlitePool, String> {
    let url = if path.starts_with("sqlite") { path.to_string() } else { format!("sqlite://{path}") };
    let options = SqliteConnectOptions::from_str(&url)
        .map_err(|e| e.to_string())?
        .create_if_missing(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(options)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS benchmarks (
            id TEXT PRIMARY KEY,
            provider TEXT NOT NULL,
            model TEXT NOT NULL,
            ttft_ms REAL,
            prefill_tps REAL,
            decode_tps REAL,
            peak_ram_mb INTEGER,
            peak_vram_mb INTEGER,
            measured_at INTEGER NOT NULL,
            kind TEXT NOT NULL,
            metadata TEXT NOT NULL
        )",
    )
    .execute(&pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(pool)
}

pub async fn latest_decode_tps(pool: &SqlitePool) -> Result<Option<f64>, String> {
    let row = sqlx::query("SELECT decode_tps FROM benchmarks ORDER BY measured_at DESC LIMIT 1")
        .fetch_optional(pool).await.map_err(|e| e.to_string())?;
    Ok(row.and_then(|r| r.get::<Option<f64>, _>("decode_tps")))
}

pub async fn record(pool: &SqlitePool, run: &BenchmarkRun) -> Result<(), String> {
    sqlx::query(
        "INSERT INTO benchmarks (id, provider, model, ttft_ms, prefill_tps, decode_tps, peak_ram_mb, peak_vram_mb, measured_at, kind, metadata)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&run.id)
    .bind(&run.provider)
    .bind(&run.model)
    .bind(run.ttft_ms)
    .bind(run.prefill_tps)
    .bind(run.decode_tps)
    .bind(run.peak_ram_mb.map(|v| v as i64))
    .bind(run.peak_vram_mb.map(|v| v as i64))
    .bind(run.measured_at_epoch as i64)
    .bind(&run.kind)
    .bind(run.metadata.to_string())
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn fetch(pool: &SqlitePool, limit: usize) -> Result<Vec<serde_json::Value>, String> {
    let rows = sqlx::query("SELECT * FROM benchmarks ORDER BY measured_at DESC LIMIT ?")
        .bind(limit as i64)
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(rows
        .iter()
        .map(|r| {
            serde_json::json!({
                "id": r.get::<String, _>("id"),
                "provider": r.get::<String, _>("provider"),
                "model": r.get::<String, _>("model"),
                "ttft_ms": r.get::<Option<f64>, _>("ttft_ms"),
                "prefill_tps": r.get::<Option<f64>, _>("prefill_tps"),
                "decode_tps": r.get::<Option<f64>, _>("decode_tps"),
                "peak_ram_mb": r.get::<Option<i64>, _>("peak_ram_mb"),
                "peak_vram_mb": r.get::<Option<i64>, _>("peak_vram_mb"),
                "measured_at": r.get::<i64, _>("measured_at"),
                "kind": r.get::<String, _>("kind"),
                "metadata": serde_json::from_str::<serde_json::Value>(&r.get::<String, _>("metadata")).unwrap_or_default(),
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::benchmark::{BenchmarkTarget, run_benchmark};
    use std::io::{Read, Write};

    #[tokio::test]
    async fn history_roundtrip() {
        let dir = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".into());
        let raw_path = format!("{dir}/agentguard_history_test.db");
        let path = format!("sqlite://{raw_path}");
        let _ = std::fs::remove_file(&raw_path);
        let pool = init_history(&path).await.unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let _ = sock.read(&mut buf);
            let mut body = String::from("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n");
            for i in 0..5 {
                body.push_str(&format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"t{i}\"}}}}]}}\n"));
            }
            body.push_str("data: [DONE]\n");
            sock.write_all(body.as_bytes()).unwrap();
        });
        let target = BenchmarkTarget { provider: "mock".into(), host: "127.0.0.1".into(), port, path: "/v1/chat/completions".into(), model: "m".into() };
        let run = run_benchmark(&target, 50, 5, 10000).unwrap();
        record(&pool, &run).await.unwrap();
        let rows = fetch(&pool, 10).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["provider"].as_str(), Some("mock"));
        handle.join().unwrap();
        let _ = std::fs::remove_file(&path);
    }
}
