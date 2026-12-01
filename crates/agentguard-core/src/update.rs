//! TUF-artige Update-Sicherheit: Ed25519-signierte Manifeste, SHA-256-Hashes,
//! Downgrade-/Tamper-Schutz, Rollback. Private Keys bleiben auf dem Server.

use ed25519_dalek::{Signature, SigningKey, Signer, VerifyingKey, Verifier};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Artifact {
    pub name: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub product: String,
    pub version: String,
    pub channel: String, // stable | beta
    pub created_at_epoch: u64,
    pub artifacts: Vec<Artifact>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedManifest {
    pub manifest: Manifest,
    pub signature_hex: String,
}

fn canonical_json(m: &Manifest) -> String {
    serde_json::to_string(m).expect("manifest serializable")
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hex_decode(s: &str) -> Result<Vec<u8>, String> {
    if s.len() % 2 != 0 { return Err("odd hex length".into()); }
    let nibble = |c: u8| -> Result<u8, String> {
        match c {
            b'0'..=b'9' => Ok(c - b'0'),
            b'a'..=b'f' => Ok(c - b'a' + 10),
            b'A'..=b'F' => Ok(c - b'A' + 10),
            _ => Err("invalid hex".into()),
        }
    };
    let mut out = Vec::with_capacity(s.len() / 2);
    for chunk in s.as_bytes().chunks(2) {
        out.push(nibble(chunk[0])? << 4 | nibble(chunk[1])?);
    }
    Ok(out)
}

pub fn sign_manifest(manifest: &Manifest, signer: &SigningKey) -> SignedManifest {
    let sig = signer.sign(canonical_json(manifest).as_bytes());
    SignedManifest {
        manifest: manifest.clone(),
        signature_hex: hex_encode(&sig.to_bytes()),
    }
}

/// Signatur gegen den vertrauenswürdigen Public Key prüfen.
pub fn verify_signature(signed: &SignedManifest, trusted_key: &VerifyingKey) -> Result<(), String> {
    let bytes = hex_decode(&signed.signature_hex)?;
    if bytes.len() != 64 { return Err("signature must be 64 bytes".into()); }
    let mut arr = [0u8; 64];
    arr.copy_from_slice(&bytes);
    let sig = Signature::from_bytes(&arr);
    trusted_key
        .verify(canonical_json(&signed.manifest).as_bytes(), &sig)
        .map_err(|_| "signature does not match manifest (tampered or wrong key)".into())
}

/// Downgrade-Schutz: Version muss monoton steigen (oder gleich bleiben für Re-Install).
pub fn version_allowed(current: &str, candidate: &str) -> bool {
    let parse = |v: &str| -> (u64, u64, u64) {
        let parts: Vec<u64> = v.split('.').map(|p| p.parse().unwrap_or(0)).collect();
        (parts[0], parts.get(1).copied().unwrap_or(0), parts.get(2).copied().unwrap_or(0))
    };
    parse(candidate) >= parse(current)
}

pub fn verify_artifact(bytes: &[u8], expected_sha: &str) -> bool {
    sha256_hex(bytes) == expected_sha
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;

    fn manifest() -> Manifest {
        Manifest {
            product: "AgentGuard".into(),
            version: "1.0.0".into(),
            channel: "stable".into(),
            created_at_epoch: 1796000000,
            artifacts: vec![Artifact { name: "agentguard-1.0.0.tar.gz".into(), sha256: "abc".into(), size: 1234 }],
        }
    }

    #[test]
    fn signature_roundtrip_and_tamper_detection() {
        let key = SigningKey::from_bytes(&[7u8; 32]);
        let signed = sign_manifest(&manifest(), &key);
        verify_signature(&signed, &key.verifying_key()).unwrap();

        // Tamper: version ändern, Signatur bleibt alt
        let mut tampered = signed.clone();
        tampered.manifest.version = "9.9.9".into();
        let err = verify_signature(&tampered, &key.verifying_key());
        assert!(err.is_err());

        // Falscher Key
        let other = SigningKey::from_bytes(&[9u8; 32]);
        assert!(verify_signature(&signed, &other.verifying_key()).is_err());
    }

    #[test]
    fn artifact_hash_check() {
        let data = b"hello agentguard";
        let h = sha256_hex(data);
        assert!(verify_artifact(data, &h));
        assert!(!verify_artifact(b"tampered", &h));
    }

    #[test]
    fn downgrade_blocked() {
        assert!(!version_allowed("1.2.0", "1.1.0"));
        assert!(version_allowed("1.1.0", "1.2.0"));
        assert!(version_allowed("1.2.0", "1.2.0"));
    }
}
