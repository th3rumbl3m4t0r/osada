//! The cluster's post-quantum certificates (Round 60), beside pki.rs's P-256 ones until every node
//! has moved over:
//!
//! - The CA signs with **SLH-DSA-SHA2-256s** (FIPS 205): hash-based, nothing but SHA-2 to break;
//!   slow to sign (it signs a node's certificate every few years), quick to check.
//! - A node's key is **ML-DSA-87** (FIPS 204): it signs every handshake of its links (rustls on
//!   aws-lc-rs signs and checks it).
//! - A node's certificate also names its **Classic McEliece** key (mceliece6688128f, about 1 MB,
//!   pqkx.rs): its sha256, as the URI `urn:osada:mceliece6688128f:sha256:<hex>` among its
//!   alternative names, so that a peer that fetched the key knows it is the node's.
//!
//! webpki checks no SLH-DSA, so link.rs's verifiers call [`verify`] for a CA of this kind.
//!
//! Files in `<data>/tls/`: `ca-pq.crt` (every node), `ca-pq.key` (the CA's node, 0600),
//! `node-pq.crt`, `node-pq.key` (ML-DSA-87, PKCS#8, 0600), `mce.pub`, `mce.key` (0600).

use std::{
    fmt,
    fs,
    path::Path,
    str::FromStr,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use der::{
    Decode, Encode,
    asn1::{BitString, Ia5String, OctetString},
    oid::{AssociatedOid, ObjectIdentifier},
};
use sha2::{Digest, Sha256};
use slh_dsa::{Sha2_256s, signature::Verifier};
use x509_cert::{
    Certificate,
    builder::{Builder, CertificateBuilder, profile::BuilderProfile},
    ext::{
        Extension,
        pkix::{BasicConstraints, ExtendedKeyUsage, KeyUsage, KeyUsages, SubjectAltName, name::GeneralName},
    },
    name::Name,
    serial_number::SerialNumber,
    spki::{AlgorithmIdentifierOwned, SignatureAlgorithmIdentifier, SubjectPublicKeyInfoOwned, SubjectPublicKeyInfoRef},
    time::{Time, Validity},
};

type CaKey = slh_dsa::SigningKey<Sha2_256s>;
type CaPublic = slh_dsa::VerifyingKey<Sha2_256s>;
type CaSignature = slh_dsa::Signature<Sha2_256s>;

pub const CA_NAME: &str = "CN=osada cluster (post-quantum)";
const CA_YEARS: u64 = 20;
const NODE_YEARS: u64 = 2;
/// id-ml-dsa-87 (NIST CSOR).
pub const ML_DSA_87: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.3.19");
const MCE_URN: &str = "urn:osada:mceliece6688128f:sha256:";
const PEM_CA_KEY: &str = "OSADA SLH-DSA-SHA2-256S PRIVATE KEY";
const SERVER_AUTH: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.6.1.5.5.7.3.1");
const CLIENT_AUTH: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.6.1.5.5.7.3.2");

#[derive(Debug)]
pub struct PqError(pub String);

impl fmt::Display for PqError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "post-quantum certificates: {}", self.0)
    }
}

impl std::error::Error for PqError {}

fn err(e: impl fmt::Display) -> PqError {
    PqError(e.to_string())
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    aws_lc_rs::rand::fill(&mut b).expect("the system's randomness");
    b
}

/// The OID the CA's signatures carry (SLH-DSA-SHA2-256s).
pub fn slh_oid() -> ObjectIdentifier {
    <CaKey as SignatureAlgorithmIdentifier>::SIGNATURE_ALGORITHM_IDENTIFIER.oid
}

/// Whether a certificate (DER) is this kind of CA's: its key is SLH-DSA.
pub fn is_pq_ca(cert: &[u8]) -> bool {
    Certificate::from_der(cert).is_ok_and(|c| c.tbs_certificate().subject_public_key_info().algorithm.oid == slh_oid())
}

/// The cluster's post-quantum CA, with its key.
pub struct PqCa {
    pub cert_pem: String,
    key: CaKey,
}

struct Profile {
    issuer: Name,
    subject: Name,
    extensions: Vec<Extension>,
}

impl BuilderProfile for Profile {
    fn get_issuer(&self, _subject: &Name) -> Name {
        self.issuer.clone()
    }

    fn get_subject(&self) -> Name {
        self.subject.clone()
    }

    fn build_extensions(&self, _spk: SubjectPublicKeyInfoRef<'_>, _issuer: SubjectPublicKeyInfoRef<'_>, _tbs: &x509_cert::TbsCertificate) -> x509_cert::builder::Result<Vec<Extension>> {
        Ok(self.extensions.clone())
    }
}

fn ext<T: AssociatedOid + Encode>(value: &T, critical: bool) -> Result<Extension, PqError> {
    Ok(Extension { extn_id: T::OID, critical, extn_value: OctetString::new(value.to_der().map_err(err)?).map_err(err)? })
}

fn validity(years: u64) -> Result<Validity, PqError> {
    let now = SystemTime::now();
    let day = Duration::from_secs(86_400);
    Ok(Validity::new(Time::try_from(now - day).map_err(err)?, Time::try_from(now + day * 365 * years as u32 + day * (years / 4) as u32).map_err(err)?))
}

fn serial() -> Result<SerialNumber, PqError> {
    let mut b = random::<16>();
    b[0] &= 0x7f;
    b[0] |= 0x01;
    SerialNumber::new(&b).map_err(err)
}

fn pem(label: &str, der: &[u8]) -> String {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD.encode(der);
    let mut out = format!("-----BEGIN {label}-----\n");
    for line in b64.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(line).unwrap_or_default());
        out.push('\n');
    }
    out.push_str(&format!("-----END {label}-----\n"));
    out
}

fn unpem(label: &str, text: &str) -> Result<Vec<u8>, PqError> {
    use base64::Engine;
    let begin = format!("-----BEGIN {label}-----");
    let end = format!("-----END {label}-----");
    let a = text.find(&begin).ok_or_else(|| PqError(format!("no {label}")))? + begin.len();
    let b = text[a..].find(&end).ok_or_else(|| PqError(format!("no end of {label}")))? + a;
    let body: String = text[a..b].chars().filter(|c| !c.is_whitespace()).collect();
    base64::engine::general_purpose::STANDARD.decode(body).map_err(err)
}

/// A certificate's DER from its PEM.
pub fn cert_der(pem_text: &str) -> Result<Vec<u8>, PqError> {
    unpem("CERTIFICATE", pem_text)
}

impl PqCa {
    pub fn new() -> Result<PqCa, PqError> {
        let (a, b, c) = (random::<32>(), random::<32>(), random::<32>());
        let key = CaKey::slh_keygen_internal(&a, &b, &c);
        let spki = SubjectPublicKeyInfoOwned::from_der(&der_of_public(key.as_ref())?).map_err(err)?;
        let name = Name::from_str(CA_NAME).map_err(err)?;
        let bc = BasicConstraints { ca: true, path_len_constraint: Some(0) };
        let ku = KeyUsage(KeyUsages::KeyCertSign | KeyUsages::CRLSign);
        let profile = Profile { issuer: name.clone(), subject: name, extensions: vec![ext(&bc, true)?, ext(&ku, true)?] };
        let cert = CertificateBuilder::new(profile, serial()?, validity(CA_YEARS)?, spki).map_err(err)?;
        let cert = cert.build::<_, CaSignature>(&key).map_err(err)?;
        Ok(PqCa { cert_pem: pem("CERTIFICATE", &cert.to_der().map_err(err)?), key })
    }

    pub fn load(dir: &Path) -> Result<PqCa, PqError> {
        let tls = dir.join("tls");
        let cert_pem = fs::read_to_string(tls.join("ca-pq.crt")).map_err(err)?;
        let raw = unpem(PEM_CA_KEY, &fs::read_to_string(tls.join("ca-pq.key")).map_err(err)?)?;
        let key = CaKey::try_from(raw.as_slice()).map_err(|_| PqError("ca-pq.key is not an SLH-DSA-SHA2-256s key".into()))?;
        let ca = PqCa { cert_pem, key };
        if ca.key.as_ref().to_bytes().as_slice() != ca_public(&cert_der(&ca.cert_pem)?)?.to_bytes().as_slice() {
            return Err(PqError("ca-pq.key is not ca-pq.crt's".into()));
        }
        Ok(ca)
    }

    /// Writes `ca-pq.crt` and `ca-pq.key` (0600); never over existing files.
    pub fn save(&self, dir: &Path) -> Result<(), PqError> {
        let tls = dir.join("tls");
        fs::create_dir_all(&tls).map_err(err)?;
        write_new(&tls.join("ca-pq.crt"), self.cert_pem.as_bytes(), 0o644)?;
        write_new(&tls.join("ca-pq.key"), pem(PEM_CA_KEY, &self.key.to_bytes()).as_bytes(), 0o600)
    }

    pub fn fingerprint(&self) -> Result<String, PqError> {
        Ok(hex::encode(Sha256::digest(cert_der(&self.cert_pem)?)))
    }

    /// A certificate for `node`'s ML-DSA-87 public key (raw, 2592 bytes) and the sha256 of its
    /// Classic McEliece public key. PEM.
    pub fn issue(&self, node: &str, ml_dsa_public: &[u8], mce_sha256: &[u8; 32]) -> Result<String, PqError> {
        if !crate::pki::valid_node_name(node) {
            return Err(PqError(format!("{node:?} is not a node name")));
        }
        if ml_dsa_public.len() != 2592 {
            return Err(PqError(format!("an ML-DSA-87 public key has 2592 bytes, not {}", ml_dsa_public.len())));
        }
        let ca = Certificate::from_der(&cert_der(&self.cert_pem)?).map_err(err)?;
        let spki = SubjectPublicKeyInfoOwned {
            algorithm: AlgorithmIdentifierOwned { oid: ML_DSA_87, parameters: None },
            subject_public_key: BitString::from_bytes(ml_dsa_public).map_err(err)?,
        };
        let san = SubjectAltName(vec![
            GeneralName::DnsName(Ia5String::new(node).map_err(err)?),
            GeneralName::UniformResourceIdentifier(Ia5String::new(&format!("{MCE_URN}{}", hex::encode(mce_sha256))).map_err(err)?),
        ]);
        let profile = Profile {
            issuer: ca.tbs_certificate().subject().clone(),
            subject: Name::from_str(&format!("CN={node}")).map_err(err)?,
            extensions: vec![
                ext(&BasicConstraints { ca: false, path_len_constraint: None }, true)?,
                ext(&KeyUsage(KeyUsages::DigitalSignature.into()), true)?,
                ext(&ExtendedKeyUsage(vec![SERVER_AUTH, CLIENT_AUTH]), false)?,
                ext(&san, false)?,
            ],
        };
        let cert = CertificateBuilder::new(profile, serial()?, validity(NODE_YEARS)?, spki).map_err(err)?;
        let cert = cert.build::<_, CaSignature>(&self.key).map_err(err)?;
        Ok(pem("CERTIFICATE", &cert.to_der().map_err(err)?))
    }
}

fn der_of_public(vk: &CaPublic) -> Result<Vec<u8>, PqError> {
    use x509_cert::spki::EncodePublicKey;
    Ok(vk.to_public_key_der().map_err(err)?.as_bytes().to_vec())
}

fn ca_public(ca_der: &[u8]) -> Result<CaPublic, PqError> {
    let ca = Certificate::from_der(ca_der).map_err(err)?;
    let spki = ca.tbs_certificate().subject_public_key_info();
    if spki.algorithm.oid != slh_oid() {
        return Err(PqError("not an SLH-DSA-SHA2-256s CA".into()));
    }
    CaPublic::try_from(spki.subject_public_key.raw_bytes()).map_err(|_| PqError("the CA's key".into()))
}

/// What [`verify`] found in a node's certificate.
#[derive(Debug, PartialEq, Eq)]
pub struct Verified {
    /// Its DNS names (the node's).
    pub names: Vec<String>,
    /// The sha256 of its Classic McEliece key.
    pub mce_sha256: Option<[u8; 32]>,
}

/// Whether the post-quantum CA `ca` (DER) signed `ee` (DER), a node's certificate for links (server
/// and client), valid at `now` (Unix seconds).
pub fn verify(ca: &[u8], ee: &[u8], now: u64) -> Result<Verified, PqError> {
    let public = ca_public(ca)?;
    let ca_cert = Certificate::from_der(ca).map_err(err)?;
    let cert = Certificate::from_der(ee).map_err(|e| PqError(format!("the certificate: {e}")))?;
    let tbs = cert.tbs_certificate();
    if cert.signature_algorithm().oid != slh_oid() || tbs.signature().oid != slh_oid() {
        return Err(PqError("not signed with SLH-DSA-SHA2-256s".into()));
    }
    if tbs.issuer() != ca_cert.tbs_certificate().subject() {
        return Err(PqError("another CA's certificate".into()));
    }
    let sig = CaSignature::try_from(cert.signature().raw_bytes()).map_err(|_| PqError("a malformed signature".into()))?;
    public.verify(&tbs.to_der().map_err(err)?, &sig).map_err(|_| PqError("not a node of this cluster: the CA's signature does not hold".into()))?;
    let v = tbs.validity();
    let (from, to) = (v.not_before.to_unix_duration().as_secs(), v.not_after.to_unix_duration().as_secs());
    if now < from || now > to {
        return Err(PqError("the certificate is not valid now".into()));
    }
    if tbs.subject_public_key_info().algorithm.oid != ML_DSA_87 {
        return Err(PqError("the node's key is not ML-DSA-87".into()));
    }
    let mut out = Verified { names: Vec::new(), mce_sha256: None };
    let (mut eku, mut leaf) = (false, false);
    for e in tbs.extensions().into_iter().flatten() {
        let body = e.extn_value.as_bytes();
        if e.extn_id == SubjectAltName::OID {
            for n in SubjectAltName::from_der(body).map_err(err)?.0 {
                match n {
                    GeneralName::DnsName(d) => out.names.push(d.to_string()),
                    GeneralName::UniformResourceIdentifier(u) => {
                        if let Some(h) = u.to_string().strip_prefix(MCE_URN) {
                            let h = hex::decode(h).map_err(err)?;
                            out.mce_sha256 = Some(h.try_into().map_err(|_| PqError("the McEliece key's hash".into()))?);
                        }
                    }
                    _ => {}
                }
            }
        } else if e.extn_id == ExtendedKeyUsage::OID {
            let u = ExtendedKeyUsage::from_der(body).map_err(err)?.0;
            eku = u.contains(&SERVER_AUTH) && u.contains(&CLIENT_AUTH);
        } else if e.extn_id == BasicConstraints::OID {
            leaf = !BasicConstraints::from_der(body).map_err(err)?.ca;
        }
    }
    if !eku || !leaf {
        return Err(PqError("not a node's certificate (usage)".into()));
    }
    Ok(out)
}

/// A node's post-quantum keys: ML-DSA-87 for its certificate, Classic McEliece for its links.
pub struct NodeKeys {
    pub ml_dsa_pkcs8: Vec<u8>,
    pub ml_dsa_public: Vec<u8>,
    pub mce_public: Vec<u8>,
    pub mce_secret: Vec<u8>,
}

impl NodeKeys {
    pub fn generate() -> Result<NodeKeys, PqError> {
        use aws_lc_rs::signature::{KeyPair, ML_DSA_87_SIGNING, PqdsaKeyPair};
        let k = PqdsaKeyPair::generate(&ML_DSA_87_SIGNING).map_err(|_| PqError("ML-DSA-87: no key".into()))?;
        let (mce_public, mce_secret) = crate::pqkx::mce_keypair();
        Ok(NodeKeys {
            ml_dsa_pkcs8: k.to_pkcs8v1().map_err(|_| PqError("ML-DSA-87: PKCS#8".into()))?.as_ref().to_vec(),
            ml_dsa_public: k.public_key().as_ref().to_vec(),
            mce_public,
            mce_secret,
        })
    }

    pub fn mce_sha256(&self) -> [u8; 32] {
        Sha256::digest(&self.mce_public).into()
    }

    pub fn exists(dir: &Path) -> bool {
        dir.join("tls/node-pq.key").exists() && dir.join("tls/mce.key").exists()
    }

    /// Writes `node-pq.key`, `mce.pub` and `mce.key`; never over existing files.
    pub fn save(&self, dir: &Path) -> Result<(), PqError> {
        let tls = dir.join("tls");
        fs::create_dir_all(&tls).map_err(err)?;
        write_new(&tls.join("mce.pub"), &self.mce_public, 0o644)?;
        write_new(&tls.join("mce.key"), &self.mce_secret, 0o600)?;
        write_new(&tls.join("node-pq.key"), pem("PRIVATE KEY", &self.ml_dsa_pkcs8).as_bytes(), 0o600)
    }

    pub fn load(dir: &Path) -> Result<NodeKeys, PqError> {
        use aws_lc_rs::signature::{KeyPair, ML_DSA_87_SIGNING, PqdsaKeyPair};
        let tls = dir.join("tls");
        let pkcs8 = unpem("PRIVATE KEY", &fs::read_to_string(tls.join("node-pq.key")).map_err(err)?)?;
        let k = PqdsaKeyPair::from_pkcs8(&ML_DSA_87_SIGNING, &pkcs8).map_err(|_| PqError("node-pq.key is not ML-DSA-87".into()))?;
        Ok(NodeKeys {
            ml_dsa_public: k.public_key().as_ref().to_vec(),
            ml_dsa_pkcs8: pkcs8,
            mce_public: fs::read(tls.join("mce.pub")).map_err(err)?,
            mce_secret: fs::read(tls.join("mce.key")).map_err(err)?,
        })
    }
}

/// The sha256 of the McEliece key a node's certificate names (unchecked: after the handshake's
/// verifier checked the certificate).
pub fn mce_sha256_of(ee: &[u8]) -> Option<[u8; 32]> {
    let cert = Certificate::from_der(ee).ok()?;
    let san = cert.tbs_certificate().extensions()?.iter().find(|e| e.extn_id == SubjectAltName::OID)?;
    SubjectAltName::from_der(san.extn_value.as_bytes()).ok()?.0.into_iter().find_map(|n| match n {
        GeneralName::UniformResourceIdentifier(u) => hex::decode(u.to_string().strip_prefix(MCE_URN)?).ok()?.try_into().ok(),
        _ => None,
    })
}

/// A certificate's public key, raw.
pub fn public_key_of(cert: &[u8]) -> Option<Vec<u8>> {
    Some(Certificate::from_der(cert).ok()?.tbs_certificate().subject_public_key_info().subject_public_key.raw_bytes().to_vec())
}

/// What a certificate is, for `osada pki status`: subject, key, signature, until.
pub fn describe(cert: &[u8]) -> String {
    let Ok(c) = Certificate::from_der(cert) else { return "not a certificate".into() };
    let t = c.tbs_certificate();
    let alg = |o: &ObjectIdentifier| match o.to_string().as_str() {
        "1.2.840.10045.2.1" => "EC (P-256)".to_string(),
        "1.2.840.10045.4.3.2" => "ECDSA P-256 SHA-256".to_string(),
        "2.16.840.1.101.3.4.3.19" => "ML-DSA-87".to_string(),
        _ if *o == slh_oid() => "SLH-DSA-SHA2-256s".to_string(),
        s => s.to_string(),
    };
    format!(
        "{}; key {}; signed with {}; until {}",
        t.subject(),
        alg(&t.subject_public_key_info().algorithm.oid),
        alg(&c.signature_algorithm().oid),
        t.validity().not_after
    )
}

pub fn write_new(path: &Path, bytes: &[u8], mode: u32) -> Result<(), PqError> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(path).map_err(|e| PqError(format!("{}: {e}", path.display())))?;
    f.write_all(bytes).map_err(err)?;
    f.sync_all().map_err(err)
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn ca_issues_and_verifies() {
        let ca = PqCa::new().unwrap();
        let ca_der = cert_der(&ca.cert_pem).unwrap();
        assert!(is_pq_ca(&ca_der));
        let keys = NodeKeys::generate().unwrap();
        assert_eq!(keys.mce_public.len(), crate::pqkx::MCE_PUBLIC_BYTES);
        let cert = ca.issue("home", &keys.ml_dsa_public, &keys.mce_sha256()).unwrap();
        let der = cert_der(&cert).unwrap();
        let v = verify(&ca_der, &der, now()).unwrap();
        assert_eq!(v, Verified { names: vec!["home".into()], mce_sha256: Some(keys.mce_sha256()) });
        // webpki reads it for the name checks link.rs makes
        let cd = rustls::pki_types::CertificateDer::from(der.clone());
        let ee = webpki::EndEntityCert::try_from(&cd).unwrap();
        ee.verify_is_valid_for_subject_name(&rustls::pki_types::ServerName::try_from("home").unwrap()).unwrap();
        assert!(ee.verify_is_valid_for_subject_name(&rustls::pki_types::ServerName::try_from("other").unwrap()).is_err());
        // not yet / no longer valid
        assert!(verify(&ca_der, &der, now() - 3 * 86_400).is_err());
        assert!(verify(&ca_der, &der, now() + 3 * 366 * 86_400).is_err());
        // a byte changed in the signed part
        let mut bad = der.clone();
        let at = bad.windows(4).position(|w| w == b"home").unwrap();
        bad[at] = b'x';
        assert!(verify(&ca_der, &bad, now()).is_err());
        // another CA
        let other = PqCa::new().unwrap();
        assert!(verify(&cert_der(&other.cert_pem).unwrap(), &der, now()).is_err());
        // the CA's own certificate is no node's
        assert!(verify(&ca_der, &ca_der, now()).is_err());
    }

    #[test]
    fn save_load() {
        let d = TempDir::new("pqpki");
        let ca = PqCa::new().unwrap();
        ca.save(d.path()).unwrap();
        assert!(ca.save(d.path()).is_err());
        let back = PqCa::load(d.path()).unwrap();
        assert_eq!(back.cert_pem, ca.cert_pem);
        let keys = NodeKeys::generate().unwrap();
        keys.save(d.path()).unwrap();
        assert!(NodeKeys::exists(d.path()));
        let k = NodeKeys::load(d.path()).unwrap();
        assert_eq!(k.ml_dsa_public, keys.ml_dsa_public);
        assert_eq!(k.mce_sha256(), keys.mce_sha256());
        use std::os::unix::fs::PermissionsExt;
        for f in ["ca-pq.key", "node-pq.key", "mce.key"] {
            assert_eq!(fs::metadata(d.path().join("tls").join(f)).unwrap().permissions().mode() & 0o777, 0o600, "{f}");
        }
    }
}
