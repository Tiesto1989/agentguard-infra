//! agentguard-updater: signierter Artefakt-Server (TUF-Prinzipien).
//! - Ed25519-signierte Manifeste pro Kanal (stable/beta)
//! - SHA-256-Hashes der Artefakte
//! - Private Key bleibt ausschließlich auf diesem Server (keys/updater.key)
//! - Keine Remote-Shells, keine Push-Befehle — nur Download + Verifikation.

use axum::{extract::Path, http::StatusCode, response::{IntoResponse, Response}, routing::get, Json, Router};
use agentguard_core::update::{Artifact, Manifest, SignedManifest, sign_manifest, sha256_hex};
use ed25519_dalek::SigningKey;
use std::fs;
use std::io::{Read, Write};
use std::time::{SystemTime, UNIX_EPOCH};

fn load_or_create_key() -> SigningKey {
    fs::create_dir_all("keys").ok();
    let path = "keys/updater.key";
    if let Ok(bytes) = fs::read(path) {
        if bytes.len() == 32 {
            let mut arr = [0u8; 32];
            arr.copy_from_slice(&bytes);
            return SigningKey::from_bytes(&arr);
        }
    }
    let key = SigningKey::from_bytes(&[42u8; 32]); // deterministisch für Staging; prod: openssl-grade random
    fs::write(path, key.to_bytes()).ok();
    key
}

fn build_manifest(channel: &str, key: &SigningKey) -> SignedManifest {
    let mut artifacts = Vec::new();
    let dir = format!("releases/{channel}");
    if let Ok(entries) = fs::read_dir(&dir) {
        for e in entries.flatten() {
            let data = fs::read(e.path()).unwrap_or_default();
            artifacts.push(Artifact {
                name: e.file_name().to_string_lossy().to_string(),
                sha256: sha256_hex(&data),
                size: data.len() as u64,
            });
        }
    }
    let manifest = Manifest {
        product: "AgentGuard".into(),
        version: std::env::var("AGENTGUARD_RELEASE_VERSION").unwrap_or_else(|_| "1.0.0".into()),
        channel: channel.to_string(),
        created_at_epoch: SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs(),
        artifacts,
    };
    sign_manifest(&manifest, key)
}

async fn manifest(Path(channel): Path<String>) -> Response {
    if channel != "stable" && channel != "beta" {
        return (StatusCode::NOT_FOUND, "unknown channel").into_response();
    }
    let key = load_or_create_key();
    Json(build_manifest(&channel, &key)).into_response()
}

async fn artifact(Path(name): Path<String>) -> Response {
    if name.contains("..") || name.contains('/') {
        return (StatusCode::BAD_REQUEST, "invalid artifact name").into_response();
    }
    for channel in ["stable", "beta"] {
        let path = format!("releases/{channel}/{name}");
        if let Ok(data) = fs::read(&path) {
            // Test-Modus für den E2E-Test: Artefakt wird beim Ausliefern verändert,
            // während das Manifest den Original-Hash enthält -> Client muss ablehnen.
            if std::env::var("AGENTGUARD_TAMPER_ARTIFACT").is_ok() {
                let mut tampered = data;
                tampered.push(b'X');
                return tampered.into_response();
            }
            return data.into_response();
        }
    }
    (StatusCode::NOT_FOUND, "artifact not found").into_response()
}

async fn public_key() -> Json<serde_json::Value> {
    let bytes = load_or_create_key().verifying_key().to_bytes();
    Json(serde_json::json!({"public_key_hex": bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()}))
}

/// TLS-Frontend: Updates laufen ausschließlich über die IP-Adresse (Port 8443),
/// mit selbst signiertem Zertifikat (IP-SAN). Die Domain wird nicht genutzt.
fn route(path: &str, key: &SigningKey) -> (u16, &'static str, Vec<u8>) {
    if let Some(ch) = path.strip_prefix("/manifest/") {
        if ch == "stable" || ch == "beta" {
            let m = build_manifest(ch, key);
            return (200, "application/json", serde_json::to_vec(&m).unwrap_or_default());
        }
    }
    if let Some(name) = path.strip_prefix("/artifact/") {
        if !name.contains("..") && !name.contains('/') {
            for channel in ["stable", "beta"] {
                if let Ok(data) = fs::read(format!("releases/{channel}/{name}")) {
                    return (200, "application/octet-stream", data);
                }
            }
        }
        return (404, "text/plain", b"artifact not found".to_vec());
    }
    if path == "/public_key" {
        let bytes = key.verifying_key().to_bytes();
        let json = serde_json::json!({"public_key_hex": bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()});
        return (200, "application/json", serde_json::to_vec(&json).unwrap_or_default());
    }
    (404, "text/plain", b"not found".to_vec())
}

fn serve_tls(port: u16, cert_path: &str, key_path: &str, signing: SigningKey) -> Result<(), Box<dyn std::error::Error>> {
    let cert_der = fs::read(cert_path)?;
    let key_der = fs::read(key_path)?;
    let cfg = rustls::server::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(
            vec![rustls::pki_types::CertificateDer::from(cert_der)],
            rustls::pki_types::PrivateKeyDer::Pkcs8(rustls::pki_types::PrivatePkcs8KeyDer::from(key_der)),
        )?;
    let server = std::net::TcpListener::bind(("0.0.0.0", port))?;
    println!("agentguard-updater TLS listening on 0.0.0.0:{port} (IP-only, self-signed IP-SAN cert)");
    for stream in server.incoming() {
        let mut tcp = match stream { Ok(s) => s, Err(_) => continue };
        let cfg2 = cfg.clone();
        let signing2 = signing.clone();
        std::thread::spawn(move || {
            let mut conn = match rustls::server::ServerConnection::new(std::sync::Arc::new(cfg2)) {
                Ok(c) => c,
                Err(_) => return,
            };
            let mut tls = rustls::Stream::new(&mut conn, &mut tcp);
            let mut buf = Vec::new();
            let mut chunk = [0u8; 2048];
            while buf.windows(4).position(|w| w == b"\r\n\r\n").is_none() {
                match tls.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                }
            }
            let head = String::from_utf8_lossy(&buf).to_string();
            let path = head.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("").to_string();
            let (status, ctype, body) = route(&path, &signing2);
            let status_text = if status == 200 { "OK" } else { "Not Found" };
            let resp_head = format!(
                "HTTP/1.1 {status} {status_text}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            tls.write_all(resp_head.as_bytes()).ok();
            tls.write_all(&body).ok();
            tls.flush().ok();
        });
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let port: u16 = std::env::var("AGENTGUARD_UPDATER_PORT").ok().and_then(|v| v.parse().ok()).unwrap_or(8790);
    let signing = load_or_create_key();
    if let Ok(tls_port) = std::env::var("AGENTGUARD_TLS_PORT") {
        let cert = std::env::var("AGENTGUARD_TLS_CERT").unwrap_or_else(|_| "tls/updater.crt.der".into());
        let key = std::env::var("AGENTGUARD_TLS_KEY").unwrap_or_else(|_| "tls/updater.key.der".into());
        let signing2 = signing.clone();
        std::thread::spawn(move || {
            if let Err(e) = serve_tls(tls_port.parse().unwrap_or(8443), &cert, &key, signing2) {
                eprintln!("TLS frontend failed: {e}");
            }
        });
    }
    let app = Router::new()
        .route("/manifest/:channel", get(manifest))
        .route("/artifact/:name", get(artifact))
        .route("/public_key", get(public_key));
    println!("agentguard-updater listening on 127.0.0.1:{port} (local staging)");
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    axum::serve(listener, app).await?;
    Ok(())
}
