use std::{io::Write, os::unix::fs::OpenOptionsExt, path::Path};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64URL, engine::general_purpose::STANDARD as B64, Engine};
use chacha20poly1305::{
    aead::{Aead, KeyInit},
    XChaCha20Poly1305, XNonce,
};
use rand::RngCore;
use sha2::{Digest, Sha256};

/// Seals secrets at rest (SFTP passwords and keys). The key lives in
/// `<data>/secret.key`, 32 random bytes, mode 0600.
pub struct Key(XChaCha20Poly1305, [u8; 32]);

impl Key {
    pub fn load_or_create(path: &Path) -> anyhow::Result<Self> {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let mut b = vec![0u8; 32];
                rand::thread_rng().fill_bytes(&mut b);
                let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
                f.write_all(&b)?;
                b
            }
            Err(e) => return Err(e.into()),
        };
        anyhow::ensure!(bytes.len() == 32, "{} must hold 32 bytes", path.display());
        let raw: [u8; 32] = bytes.as_slice().try_into()?;
        Ok(Key(XChaCha20Poly1305::new_from_slice(&bytes)?, raw))
    }

    /// A key of its own for `what` (a storage group's pieces, Round 26), made from this one: every
    /// node with this server's secret.key makes the same.
    pub fn derive(&self, what: &str) -> [u8; 32] {
        derive_raw(&self.1, what)
    }

    pub fn seal(&self, plain: &[u8]) -> String {
        let mut nonce = [0u8; 24];
        rand::thread_rng().fill_bytes(&mut nonce);
        let ct = self.0.encrypt(XNonce::from_slice(&nonce), plain).expect("encrypt");
        let mut out = nonce.to_vec();
        out.extend(ct);
        B64.encode(out)
    }

    pub fn open(&self, sealed: &str) -> Option<Vec<u8>> {
        let raw = B64.decode(sealed).ok()?;
        if raw.len() < 24 {
            return None;
        }
        self.0.decrypt(XNonce::from_slice(&raw[..24]), &raw[24..]).ok()
    }
}

/// [`Key::derive`] from secret.key's bytes (`osada pieces-open`, without a running server).
pub fn derive_raw(raw: &[u8; 32], what: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"osada derive v1\0");
    h.update(what.as_bytes());
    h.update(b"\0");
    h.update(raw);
    h.finalize().into()
}

/// The name a storage group's key is derived for.
pub fn pieces_key_name(group: &str) -> String {
    format!("pieces of storage group {group}")
}

pub fn random_token(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut b);
    B64URL.encode(b)
}

pub fn sha256_hex(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}
