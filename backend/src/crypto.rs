use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use rand::RngCore;
use sha2::{Digest, Sha256};

/// AES-256-GCM: 输出 = nonce(12B) || ciphertext
pub fn encrypt(master_key: &str, plaintext: &[u8]) -> Vec<u8> {
    let key = derive_key(master_key);
    let cipher = Aes256Gcm::new((&key).into());
    let mut nonce_bytes = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ct = cipher
        .encrypt(nonce, Payload { msg: plaintext, aad: b"lst-monitor" })
        .expect("encrypt failed");
    let mut out = Vec::with_capacity(12 + ct.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ct);
    out
}

pub fn decrypt(master_key: &str, data: &[u8]) -> anyhow::Result<Vec<u8>> {
    if data.len() < 13 {
        anyhow::bail!("ciphertext too short");
    }
    let key = derive_key(master_key);
    let cipher = Aes256Gcm::new((&key).into());
    let (n, ct) = data.split_at(12);
    let pt = cipher
        .decrypt(
            Nonce::from_slice(n),
            Payload { msg: ct, aad: b"lst-monitor" },
        )
        .map_err(|_| anyhow::anyhow!("AES 解密失败（密钥不匹配或密文损坏）"))?;
    Ok(pt)
}

fn derive_key(master_key: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(master_key.as_bytes());
    hasher.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let data = b"secret-password-123";
        let enc = encrypt("k1", data);
        assert_ne!(enc, data);
        assert_eq!(decrypt("k1", &enc).unwrap(), data);
    }
}
