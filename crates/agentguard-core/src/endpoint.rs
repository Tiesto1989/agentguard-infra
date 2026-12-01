//! Update-Endpunkt: Die VPS-IP steckt AES-256-GCM-verschlüsselt im Binary.
//! Verbindung ausschließlich über die IP-Adresse (Port 443) mit TLS
//! (Let's-Encrypt-Zertifikat mit IP-SAN, bereits auf dem VPS vorhanden).
//! Die Domain wird für Updates nicht verwendet und bleibt unangetastet.

use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;

// Schlüssel im Binary — die IP ist damit nicht mehr im Klartext lesbar (strings -a / Binärgrep).
const ENDPOINT_KEY: [u8; 32] = [
    0x72, 0xd2, 0xe6, 0xe9, 0x12, 0x47, 0x1d, 0x9f, 0x61, 0xa2, 0xcb, 0xdb, 0xe2, 0x38, 0xc5, 0x01,
    0xc7, 0xf9, 0x88, 0xf0, 0x11, 0xe0, 0x83, 0x60, 0xda, 0x8f, 0x2d, 0x72, 0x5e, 0xe9, 0xd9, 0x78,
];

const ENDPOINT_BLOB: &str = "jfrgP4Y2quo7zspgHKOh1voG5FkcxaE3r0zfp5rXUVfyMtRMBGUpsb0fzIYMXw6PsGTNjdbNxOVlMdr2lfyzCi+20ql0TtOSfLzOBOkAN5TjzcddGk0=";

pub struct UpdateEndpoint {
    pub ip: String,
    pub port: u16,
    pub path: String,
}

pub fn decode_update_endpoint() -> Result<UpdateEndpoint, String> {
    let data = BASE64.decode(ENDPOINT_BLOB).map_err(|e| e.to_string())?;
    if data.len() < 13 {
        return Err("endpoint blob too short".into());
    }
    let nonce = Nonce::<aes_gcm::aead::consts::U12>::from_slice(&data[..12]);
    let plain = Aes256Gcm::new_from_slice(&ENDPOINT_KEY)
        .map_err(|e| e.to_string())?
        .decrypt(nonce, &data[12..])
        .map_err(|_| "endpoint decryption failed (wrong key)".to_string())?;
    let v: serde_json::Value = serde_json::from_str(&String::from_utf8_lossy(&plain)).map_err(|e| e.to_string())?;
    Ok(UpdateEndpoint {
        ip: v["ip"].as_str().unwrap_or_default().to_string(),
        port: v["port"].as_u64().unwrap_or(443) as u16,
        path: v["path"].as_str().unwrap_or("/updates").to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_decodes() {
        let ep = decode_update_endpoint().unwrap();
        // The endpoint IP is deliberately not named in public source.
        assert!(!ep.ip.is_empty() && ep.ip.contains('.'));
        assert_eq!(ep.port, 443);
        assert_eq!(ep.path, "/updates");
    }

    #[test]
    fn ip_not_plaintext_in_blob() {
        // The endpoint IP must never appear as plaintext in the blob.
        let ep = decode_update_endpoint().unwrap();
        assert!(!ENDPOINT_BLOB.contains(&ep.ip));
    }

}
