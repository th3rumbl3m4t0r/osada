//! Node links' own key exchange (Round 60): **X25519 + ML-KEM-1024 + Classic McEliece**
//! (mceliece6688128f), one TLS 1.3 group of private use ([`GROUP`]) that only osada nodes offer.
//!
//! The dialing node knows the other's McEliece public key (about 1 MB, fetched once over a link
//! and checked against the sha256 its certificate carries, pqpki.rs); its key share is its X25519
//! public key, an ML-KEM-1024 encapsulation key, a McEliece ciphertext to the other's key and that
//! key's id. The other answers with its X25519 public key and an ML-KEM ciphertext. The secret is
//! ML-KEM's, X25519's and McEliece's together: the session stays secret while any one holds, and
//! X25519 and ML-KEM are new each time (forward secrecy).
//!
//! The McEliece key cannot travel in a handshake (a key share has at most 65535 bytes); its
//! ciphertext does (208 bytes).

use std::sync::Arc;

use aws_lc_rs::{
    agreement::{self, EphemeralPrivateKey, UnparsedPublicKey, X25519},
    kem::{Ciphertext as KemCiphertext, DecapsulationKey, EncapsulationKey, ML_KEM_1024},
    rand::SystemRandom,
};
use classic_mceliece_rust as mce;
use rustls::{
    Error, NamedGroup, ProtocolVersion,
    crypto::{ActiveKeyExchange, CompletedKeyExchange, SharedSecret, SupportedKxGroup},
};
use sha2::{Digest, Sha256};

/// The group's number: 0xFE60, in TLS's range for private use (0xFE00-0xFEFF).
pub const GROUP: u16 = 0xFE60;
pub const MCE_PUBLIC_BYTES: usize = mce::CRYPTO_PUBLICKEYBYTES;
pub const MCE_SECRET_BYTES: usize = mce::CRYPTO_SECRETKEYBYTES;
const MCE_CT: usize = mce::CRYPTO_CIPHERTEXTBYTES;
const X: usize = 32;
const EK: usize = 1568;
const CT: usize = 1568;
const KID: usize = 8;

pub fn group() -> NamedGroup {
    NamedGroup::from(GROUP)
}

fn fail(what: &str) -> Error {
    Error::General(format!("osada's key exchange: {what}"))
}

/// A key's id in a key share: the start of its sha256.
pub fn key_id(public: &[u8]) -> [u8; KID] {
    let h = Sha256::digest(public);
    h[..KID].try_into().expect("8 bytes")
}

/// A new Classic McEliece key pair (public, secret), in a thread of its own (the reference code
/// wants a big stack).
pub fn mce_keypair() -> (Vec<u8>, Vec<u8>) {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let (pk, sk) = mce::keypair_boxed(&mut rand::rngs::OsRng);
            (pk.as_ref().to_vec(), sk.as_ref().to_vec())
        })
        .expect("a thread")
        .join()
        .expect("McEliece's key generation")
}

/// A peer's McEliece public key, checked for its length.
#[derive(Clone)]
pub struct PeerKey(Arc<Box<[u8; MCE_PUBLIC_BYTES]>>);

impl PeerKey {
    pub fn new(bytes: &[u8]) -> Option<PeerKey> {
        let b: Box<[u8; MCE_PUBLIC_BYTES]> = bytes.to_vec().into_boxed_slice().try_into().ok()?;
        Some(PeerKey(Arc::new(b)))
    }

    pub fn sha256(&self) -> [u8; 32] {
        Sha256::digest(self.0.as_slice()).into()
    }
}

impl std::fmt::Debug for PeerKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PeerKey({})", hex::encode(key_id(self.0.as_slice())))
    }
}

/// This node's McEliece secret key, for the links it takes.
#[derive(Clone)]
pub struct OwnKey {
    secret: Arc<Box<[u8; MCE_SECRET_BYTES]>>,
    id: [u8; KID],
}

impl OwnKey {
    pub fn new(public: &[u8], secret: &[u8]) -> Option<OwnKey> {
        let s: Box<[u8; MCE_SECRET_BYTES]> = secret.to_vec().into_boxed_slice().try_into().ok()?;
        (public.len() == MCE_PUBLIC_BYTES).then(|| OwnKey { secret: Arc::new(s), id: key_id(public) })
    }
}

impl std::fmt::Debug for OwnKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "OwnKey({})", hex::encode(self.id))
    }
}

/// The dialer's side: it knows the other's McEliece key.
#[derive(Debug)]
pub struct Dialer(pub PeerKey);

/// The side that takes links: it holds its own McEliece key.
#[derive(Debug)]
pub struct Taker(pub OwnKey);

struct Active {
    x: EphemeralPrivateKey,
    dk: DecapsulationKey<aws_lc_rs::kem::AlgorithmId>,
    mce_secret: Vec<u8>,
    share: Vec<u8>,
}

impl SupportedKxGroup for Dialer {
    fn start(&self) -> Result<Box<dyn ActiveKeyExchange>, Error> {
        let rng = SystemRandom::new();
        let x = EphemeralPrivateKey::generate(&X25519, &rng).map_err(|_| fail("X25519"))?;
        let xp = x.compute_public_key().map_err(|_| fail("X25519"))?;
        let dk = DecapsulationKey::generate(&ML_KEM_1024).map_err(|_| fail("ML-KEM"))?;
        let ek = dk.encapsulation_key().map_err(|_| fail("ML-KEM"))?.key_bytes().map_err(|_| fail("ML-KEM"))?;
        let pk = mce::PublicKey::from(self.0.0.as_ref().clone());
        let (ct, ss) = std::thread::scope(|s| {
            let h = std::thread::Builder::new().stack_size(16 << 20).spawn_scoped(s, || {
                let (ct, ss) = mce::encapsulate_boxed(&pk, &mut rand::rngs::OsRng);
                (ct.as_ref().to_vec(), ss.as_ref().to_vec())
            });
            h.map_err(|_| fail("a thread"))?.join().map_err(|_| fail("McEliece"))
        })?;
        let mut share = Vec::with_capacity(X + EK + MCE_CT + KID);
        share.extend_from_slice(xp.as_ref());
        share.extend_from_slice(ek.as_ref());
        share.extend_from_slice(&ct);
        share.extend_from_slice(&key_id(self.0.0.as_slice()));
        Ok(Box::new(Active { x, dk, mce_secret: ss, share }))
    }

    fn name(&self) -> NamedGroup {
        group()
    }

    fn usable_for_version(&self, v: ProtocolVersion) -> bool {
        v == ProtocolVersion::TLSv1_3
    }
}

impl ActiveKeyExchange for Active {
    fn complete(self: Box<Self>, peer: &[u8]) -> Result<SharedSecret, Error> {
        if peer.len() != X + CT {
            return Err(fail("the answer's length"));
        }
        let ss_x = agreement::agree_ephemeral(self.x, &UnparsedPublicKey::new(&X25519, &peer[..X]), fail("X25519"), |k| Ok(k.to_vec()))?;
        let ss_k = self.dk.decapsulate(KemCiphertext::from(&peer[X..])).map_err(|_| fail("ML-KEM"))?;
        let mut secret = ss_k.as_ref().to_vec();
        secret.extend_from_slice(&ss_x);
        secret.extend_from_slice(&self.mce_secret);
        Ok(SharedSecret::from(secret))
    }

    fn pub_key(&self) -> &[u8] {
        &self.share
    }

    fn group(&self) -> NamedGroup {
        group()
    }
}

impl SupportedKxGroup for Taker {
    fn start(&self) -> Result<Box<dyn ActiveKeyExchange>, Error> {
        // only a dialer starts (it knows the other's key)
        Err(fail("not as a client"))
    }

    fn start_and_complete(&self, peer: &[u8]) -> Result<CompletedKeyExchange, Error> {
        if peer.len() != X + EK + MCE_CT + KID {
            return Err(fail("the key share's length"));
        }
        let (xp, rest) = peer.split_at(X);
        let (ek, rest) = rest.split_at(EK);
        let (ct, kid) = rest.split_at(MCE_CT);
        if kid != self.0.id {
            return Err(fail("the dialer used another McEliece key of this node (an old one?)"));
        }
        let rng = SystemRandom::new();
        let x = EphemeralPrivateKey::generate(&X25519, &rng).map_err(|_| fail("X25519"))?;
        let my_x = x.compute_public_key().map_err(|_| fail("X25519"))?;
        let ss_x = agreement::agree_ephemeral(x, &UnparsedPublicKey::new(&X25519, xp), fail("X25519"), |k| Ok(k.to_vec()))?;
        let ek = EncapsulationKey::new(&ML_KEM_1024, ek).map_err(|_| fail("ML-KEM's key"))?;
        let (kct, ss_k) = ek.encapsulate().map_err(|_| fail("ML-KEM"))?;
        let ct: [u8; MCE_CT] = ct.try_into().map_err(|_| fail("McEliece's ciphertext"))?;
        let sk = mce::SecretKey::from(self.0.secret.as_ref().clone());
        let ss_m = std::thread::scope(|s| {
            let h = std::thread::Builder::new().stack_size(16 << 20).spawn_scoped(s, || {
                let ct = mce::Ciphertext::from(ct);
                mce::decapsulate_boxed(&ct, &sk).as_ref().to_vec()
            });
            h.map_err(|_| fail("a thread"))?.join().map_err(|_| fail("McEliece"))
        })?;
        let mut secret = ss_k.as_ref().to_vec();
        secret.extend_from_slice(&ss_x);
        secret.extend_from_slice(&ss_m);
        let mut pub_key = my_x.as_ref().to_vec();
        pub_key.extend_from_slice(kct.as_ref());
        Ok(CompletedKeyExchange { group: group(), pub_key, secret: SharedSecret::from(secret) })
    }

    fn name(&self) -> NamedGroup {
        group()
    }

    fn usable_for_version(&self, v: ProtocolVersion) -> bool {
        v == ProtocolVersion::TLSv1_3
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_agree() {
        let (pk, sk) = mce_keypair();
        let dialer = Dialer(PeerKey::new(&pk).unwrap());
        let taker = Taker(OwnKey::new(&pk, &sk).unwrap());
        let a = dialer.start().unwrap();
        assert_eq!(a.pub_key().len(), X + EK + MCE_CT + KID);
        let done = taker.start_and_complete(a.pub_key()).unwrap();
        let mine = a.complete(&done.pub_key).unwrap();
        assert_eq!(mine.secret_bytes(), done.secret.secret_bytes());
        assert_eq!(mine.secret_bytes().len(), 96);
        // another node's key: refused by its id
        let (pk2, _) = mce_keypair();
        let b = Dialer(PeerKey::new(&pk2).unwrap()).start().unwrap();
        assert!(taker.start_and_complete(b.pub_key()).is_err());
        // a changed ciphertext: the secrets differ (McEliece rejects implicitly)
        let c = dialer.start().unwrap();
        let mut share = c.pub_key().to_vec();
        share[X + EK + 3] ^= 1;
        let done = taker.start_and_complete(&share).unwrap();
        assert_ne!(c.complete(&done.pub_key).unwrap().secret_bytes(), done.secret.secret_bytes());
    }
}
