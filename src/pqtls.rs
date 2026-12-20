//! TLS's crypto for every connection osada makes or takes (Round 60): rustls on aws-lc-rs, with
//! the hybrid post-quantum key exchange X25519MLKEM768 first (X25519 and ML-KEM-768 together:
//! the session stays secret while either holds).
//!
//! Without a hybrid, P-384 comes before X25519 and P-256 (256-bit curves are reported weakened:
//! NSA's advisory of 2026-12-02; Mozilla ranks P-384 first too). That order counts where osada is
//! the client (a server without the hybrid picks from it); as a server, a classic client gets the
//! curve it sent a key share for (rustls takes it rather than ask again).
//!
//! Node links (link.rs) are between osada nodes only: hybrid first, X25519 only for a node from
//! before Round 60; `OSADA_LINK_PQ=require` refuses anything but the hybrid (every node upgraded).

use std::sync::Arc;

use rustls::crypto::{
    CryptoProvider,
    aws_lc_rs::{default_provider, kx_group},
};

/// For HTTPS (osada's sites, the edge, ACME's challenges) and outgoing requests.
pub fn provider() -> CryptoProvider {
    let mut p = default_provider();
    p.kx_groups = vec![kx_group::X25519MLKEM768, kx_group::SECP384R1, kx_group::X25519, kx_group::SECP256R1];
    p
}

/// Whether node links take nothing but the hybrid key exchange.
pub fn link_pq_required() -> bool {
    std::env::var("OSADA_LINK_PQ").is_ok_and(|v| v.trim() == "require")
}

/// For node links.
pub fn link_provider() -> Arc<CryptoProvider> {
    let mut p = default_provider();
    p.kx_groups = if link_pq_required() { vec![kx_group::X25519MLKEM768] } else { vec![kx_group::X25519MLKEM768, kx_group::X25519] };
    Arc::new(p)
}

/// Once, before any TLS: the process's default (reqwest's clients use it).
pub fn install() {
    let _ = provider().install_default();
}

/// An HTTP client's builder, on [`provider`] (the default installed first: tests and tools that
/// skip main).
pub fn http() -> reqwest::ClientBuilder {
    install();
    reqwest::Client::builder()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hybrid_first() {
        assert_eq!(provider().kx_groups[0].name(), rustls::NamedGroup::X25519MLKEM768);
        assert_eq!(provider().kx_groups[1].name(), rustls::NamedGroup::secp384r1);
        assert_eq!(link_provider().kx_groups[0].name(), rustls::NamedGroup::X25519MLKEM768);
    }

    /// A handshake between [`provider`]'s two ends agrees on the hybrid; a classic client gets
    /// the curve it sent a share for; osada as the client of a classic server gets P-384.
    #[tokio::test]
    async fn handshake_agrees_on_the_hybrid() {
        use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
        let key = rcgen::KeyPair::generate().unwrap();
        let cert = rcgen::CertificateParams::new(vec!["pq.test".to_string()]).unwrap().self_signed(&key).unwrap();
        let der = CertificateDer::from(cert.der().to_vec());
        let server = rustls::ServerConfig::builder_with_provider(Arc::new(provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![der.clone()], PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())))
            .unwrap();
        let server = tokio_rustls::TlsAcceptor::from(Arc::new(server));
        for (offer, want) in [
            (None, rustls::NamedGroup::X25519MLKEM768),
            (Some(vec![kx_group::X25519, kx_group::SECP384R1]), rustls::NamedGroup::X25519),
        ] {
            let mut p = provider();
            if let Some(o) = offer {
                p.kx_groups = o;
            }
            let mut roots = rustls::RootCertStore::empty();
            roots.add(der.clone()).unwrap();
            let client = rustls::ClientConfig::builder_with_provider(Arc::new(p))
                .with_protocol_versions(&[&rustls::version::TLS13])
                .unwrap()
                .with_root_certificates(roots)
                .with_no_client_auth();
            let client = tokio_rustls::TlsConnector::from(Arc::new(client));
            let (a, b) = tokio::io::duplex(1 << 16);
            let s = server.clone();
            let srv = tokio::spawn(async move { s.accept(b).await.unwrap().get_ref().1.negotiated_key_exchange_group().unwrap().name() });
            let c = client.connect(ServerName::try_from("pq.test").unwrap(), a).await.unwrap();
            assert_eq!(c.get_ref().1.negotiated_key_exchange_group().unwrap().name(), want);
            assert_eq!(srv.await.unwrap(), want);
        }
        // osada's client, a server with classic curves only
        let mut classic = provider();
        classic.kx_groups = vec![kx_group::X25519, kx_group::SECP256R1, kx_group::SECP384R1];
        let server = rustls::ServerConfig::builder_with_provider(Arc::new(classic))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![der.clone()], PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())))
            .unwrap();
        let server = tokio_rustls::TlsAcceptor::from(Arc::new(server));
        let mut roots = rustls::RootCertStore::empty();
        roots.add(der).unwrap();
        let client = rustls::ClientConfig::builder_with_provider(Arc::new(provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let (a, b) = tokio::io::duplex(1 << 16);
        let srv = tokio::spawn(async move { server.accept(b).await.unwrap().get_ref().1.negotiated_key_exchange_group().unwrap().name() });
        let c = tokio_rustls::TlsConnector::from(Arc::new(client)).connect(ServerName::try_from("pq.test").unwrap(), a).await.unwrap();
        assert_eq!(c.get_ref().1.negotiated_key_exchange_group().unwrap().name(), rustls::NamedGroup::secp384r1);
        assert_eq!(srv.await.unwrap(), rustls::NamedGroup::secp384r1);
    }
}
