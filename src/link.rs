//! Node links (§6.3): one long-lived QUIC connection per pair of nodes,
//! mutually authenticated with the cluster's certificates (pki.rs), which
//! carries everything between them on streams of its own.
//!
//! - **Either side may dial.** A node at home dials the public node and keeps
//!   the link up (keep-alives every 10 s also keep the NAT's mapping); the
//!   public node then uses the same connection the other way. No port at
//!   home needs to be open.
//! - **Who is who.** The dialer checks that the other side's certificate
//!   names the node it meant to reach (rustls does, against the cluster CA).
//!   The accepting side requires a certificate from the cluster CA and that
//!   it names the node the dialer says it is in its hello.
//! - **One link per pair.** When both dial at once, both keep the connection
//!   dialed by the node whose name sorts first, and close the other.
//!
//! On the wire, each exchange is a bidirectional stream: frames of a 4-byte
//! big-endian length and JSON, the first stream of a connection being the
//! hellos. A stream of a kind (`Link::open_stream`, the edge's HTTP relay)
//! starts with one frame each way, its head, and carries raw bytes after.

use std::{
    collections::BTreeMap,
    fmt,
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use quinn::{
    Connection, Endpoint, RecvStream, SendStream,
    crypto::rustls::{QuicClientConfig, QuicServerConfig},
};
use rustls::pki_types::{CertificateDer, ServerName};
use serde::{Deserialize, Serialize};

use crate::{
    overlay::{Router, VirtSocket},
    pki::NodeTls,
    placement::NodeId,
};

pub const ALPN: &[u8] = b"shelf-node/1";
const MAX_FRAME: usize = 16 << 20;
/// The first frame of a connection, from whoever it may be: a hello, or a join with its keys.
const FIRST_FRAME: usize = 64 << 10;
/// Connections whose other end is not known yet: in all, and of one network.
const ASKING: usize = 256;
const ASKING_EACH: usize = 16;

static ASKERS: Mutex<(usize, BTreeMap<String, usize>)> = Mutex::new((0, BTreeMap::new()));

/// A connection that has not said who it is yet, counted until it has or is over.
struct Asking(Option<String>);

impl Asking {
    /// With how many there are now. Err: too many (true: in all, not of this address).
    fn of(ip: std::net::IpAddr, routed: bool) -> Result<(Asking, usize), bool> {
        // (through other nodes only nodes come)
        if routed {
            return Ok((Asking(None), 0));
        }
        let net = crate::limiter::net(ip.to_canonical());
        let mut g = ASKERS.lock().unwrap_or_else(|e| e.into_inner());
        let n = g.1.get(&net).copied().unwrap_or(0);
        if n >= ASKING_EACH && !ip.is_loopback() {
            return Err(false);
        }
        if g.0 >= ASKING {
            return Err(true);
        }
        g.0 += 1;
        g.1.insert(net.clone(), n + 1);
        Ok((Asking(Some(net)), g.0))
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        let Some(net) = self.0.take() else { return };
        let mut g = ASKERS.lock().unwrap_or_else(|e| e.into_inner());
        g.0 = g.0.saturating_sub(1);
        if let Some(n) = g.1.get_mut(&net) {
            *n -= 1;
            if *n == 0 {
                g.1.remove(&net);
            }
        }
    }
}
// a link that is gone is known within IDLE (a peer that stopped says so at once: close_and_wait)
const KEEP_ALIVE: Duration = Duration::from_secs(5);
const IDLE: Duration = Duration::from_secs(15);
/// A routed link (crate::overlay) lives through a path being replaced (a gateway gone: the others
/// learn within 5 to 15 s).
const ROUTED_IDLE: Duration = Duration::from_secs(40);
/// Handshake data held out of order (Round 60): a post-quantum chain is ~85 KB (two SLH-DSA
/// signatures), past quinn's 16 KiB, and a routed path (1200-byte packets) reorders it.
const CRYPTO_BUFFER: usize = 1 << 20;

/// Whether a McEliece dial failed in TLS itself (an alert, 0x100-0x1ff), the other side refusing
/// the key: then it is fetched again; not for a lost path or a transport error.
fn key_refused(e: &quinn::ConnectionError) -> bool {
    let code = match e {
        quinn::ConnectionError::TransportError(t) => t.code,
        quinn::ConnectionError::ConnectionClosed(c) => c.error_code,
        _ => return false,
    };
    (0x100..0x200).contains(&u64::from(code))
}
/// How long an invitation's handshake may take ([`Link::invite`]).
const CONNECT: Duration = Duration::from_secs(10);
/// Closing codes.
const REFUSED: u32 = 1;
const DUPLICATE: u32 = 2;
/// Stream kinds that are bulk traffic (crate::overlay's classes, Round 26's end): pieces of storage
/// groups, live backups, copies of sites, the nightly backup's parts, edge copies, files of a node's
/// disk for another node's files service.
pub const BULK_KINDS: &[&str] = &["piece", "live-backup", "web-mirror", "node-backup", "cache", "vfs", "files-db"];

#[derive(Debug)]
pub struct LinkError(pub String);

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "node link: {}", self.0)
    }
}

impl std::error::Error for LinkError {}

fn err(e: impl fmt::Display) -> LinkError {
    LinkError(e.to_string())
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum Frame {
    Hello { node: String, version: String },
    Ping { n: u64 },
    Pong { n: u64 },
    Join {
        node: String,
        token: String,
        public_key: String,
        /// Round 60: the joining node's ML-DSA-87 public key (hex) and its McEliece key's sha256.
        #[serde(default)]
        ml_dsa_public: String,
        #[serde(default)]
        mce_sha256: String,
    },
    /// The CA's node dialing a node that waits to join (`Link::invite`, `wait_join`): who it is
    /// and the cluster's CA, which must be the token's before the waiting node says more.
    Invite { by: String, ca_pem: String },
    Joined {
        cert_pem: String,
        ca_pem: String,
        #[serde(default)]
        node: String,
        #[serde(default)]
        by: String,
        /// Round 60: the cluster's post-quantum CA (PEM), trusted from the start.
        #[serde(default)]
        ca_pq_pem: String,
        /// Round 60: the node's post-quantum certificate (PEM; empty: none asked or given).
        #[serde(default)]
        pq_cert_pem: String,
    },
    Call { body: serde_json::Value },
    Reply { body: serde_json::Value },
    Stream { kind: String, head: serde_json::Value },
    /// Packets for the routed endpoint on a stream of the link (crate::overlay).
    Tunnel,
    /// A node's live links (crate::overlay).
    Lsa { lsa: crate::overlay::Lsa },
}

/// What a node does with a stream of a kind another opens ([`Link::open_stream`]): the other node,
/// the kind, the head, and the stream; it answers with [`write_head`], then bytes.
pub type StreamHandler =
    Arc<dyn Fn(NodeId, String, serde_json::Value, SendStream, RecvStream) -> futures_util::future::BoxFuture<'static, ()> + Send + Sync>;

/// The head of the answer on a stream of a kind.
pub async fn write_head(send: &mut SendStream, head: serde_json::Value) -> Result<(), LinkError> {
    write_frame(send, &Frame::Reply { body: head }).await
}

/// Reads the head of the answer on a stream of a kind.
pub async fn read_head(recv: &mut RecvStream) -> Result<serde_json::Value, LinkError> {
    match read_frame(recv).await? {
        Frame::Reply { body } => Ok(body),
        other => Err(LinkError(format!("expected a head, got {other:?}"))),
    }
}

/// What a node answers when another calls it ([`Link::call`]).
pub type CallHandler = Arc<dyn Fn(&NodeId, serde_json::Value) -> serde_json::Value + Send + Sync>;

/// Where messages from other nodes go ([`Link::send`]): who sent it, and the bytes.
pub type Inbox = tokio::sync::mpsc::UnboundedSender<(NodeId, Vec<u8>)>;

/// The largest message ([`Link::send`]).
pub const MAX_MESSAGE: usize = 64 << 20;
const CALL_TIMEOUT: Duration = Duration::from_secs(10);

/// A node asking to join (§6.2): its name, the token's secret, and its
/// public key (P-256, raw, hex).
#[derive(Clone, Debug)]
pub struct JoinRequest {
    pub node: String,
    pub token: String,
    pub public_key: String,
    /// Round 60: its ML-DSA-87 public key and McEliece key's sha256 (hex; empty: an older node).
    pub ml_dsa_public: String,
    pub mce_sha256: String,
}

/// Its certificate and the cluster CA's, PEM.
#[derive(Clone, Debug)]
pub struct JoinGrant {
    pub cert_pem: String,
    pub ca_pem: String,
    /// The id the node has (its certificate's name).
    pub node: String,
    /// The node that let it in (the voter it learns the cluster from).
    pub by: String,
    /// The post-quantum CA (PEM; empty: none, or the node that let it in is older).
    pub ca_pq_pem: String,
    /// Its post-quantum certificate (PEM; empty: none).
    pub pq_cert_pem: String,
}

/// What the CA's node does with a join request; `Err` says why not, to the
/// joining node.
pub type JoinHandler = Arc<dyn Fn(JoinRequest) -> Result<JoinGrant, String> + Send + Sync>;

struct Live {
    conn: Connection,
    /// The node that dialed it.
    dialer: NodeId,
}

/// Round 60: what dialing with McEliece needs.
struct Pq {
    base: Arc<rustls::crypto::CryptoProvider>,
    cas: Arc<Vec<CertificateDer<'static>>>,
    my_cert: CertificateDer<'static>,
    my_key: rustls::pki_types::PrivateKeyDer<'static>,
    transport: Arc<quinn::TransportConfig>,
    rtransport: Arc<quinn::TransportConfig>,
    /// This node's McEliece public key (other nodes fetch it: the stream kind `mce-key`).
    mce_public: Option<Arc<Vec<u8>>>,
    dir: Option<std::path::PathBuf>,
    /// Other nodes' McEliece keys (on disk in `tls/peers/<node>.mce`).
    peer_keys: Mutex<BTreeMap<NodeId, crate::pqkx::PeerKey>>,
    /// Client configurations by the key they dial with, and whether routed.
    dialers: Mutex<BTreeMap<([u8; 32], bool), quinn::ClientConfig>>,
    /// Links this node dialed with McEliece, since it started.
    mce_links: AtomicU64,
}

/// A link's TLS as a dialer: the cluster's CAs, this node's certificate.
fn client_tls(
    provider: &Arc<rustls::crypto::CryptoProvider>,
    cas: &Arc<Vec<CertificateDer<'static>>>,
    cert: &CertificateDer<'static>,
    key: &rustls::pki_types::PrivateKeyDer<'static>,
) -> Result<rustls::ClientConfig, LinkError> {
    let mut c = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(err)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(ClusterCa { cas: cas.clone(), provider: provider.clone() }))
        .with_client_auth_cert(vec![cert.clone()], key.clone_key())
        .map_err(err)?;
    c.alpn_protocols = vec![ALPN.to_vec()];
    Ok(c)
}

pub struct Link {
    me: NodeId,
    endpoint: Endpoint,
    /// The cluster CA (PEM) whose certificate this node shows, shown to a node waiting to join
    /// ([`Link::invite`]).
    ca_pem: String,
    /// The post-quantum CA (PEM; empty: none), for a node that joins (Round 60).
    ca_pq_pem: String,
    /// Round 60: what dials with osada's McEliece key exchange takes (pqkx.rs).
    pq: Pq,
    /// For [`Link::invite`]: this node's certificate, any server certificate (a node waiting to
    /// join has none from the CA yet; it is trusted for nothing but answering the invitation).
    invite_client: quinn::ClientConfig,
    links: Mutex<BTreeMap<NodeId, Live>>,
    /// Links through other nodes (Round 26, crate::overlay), on the routed endpoint.
    routed: Mutex<BTreeMap<NodeId, Live>>,
    /// The same for bulk traffic, where its path differs from the rest's (Round 26's end).
    routed_bulk: Mutex<BTreeMap<NodeId, Live>>,
    /// Bulk links being dialed.
    bulk_dialing: Mutex<std::collections::BTreeSet<NodeId>>,
    /// Itself, for what it starts on its own (a bulk link dialed when first needed).
    weak: std::sync::Weak<Link>,
    overlay: Endpoint,
    pub router: Arc<Router>,
    pings: AtomicU64,
    joins: Mutex<Option<JoinHandler>>,
    calls: Mutex<Option<CallHandler>>,
    inbox: Mutex<Option<Inbox>>,
    streams: Mutex<Option<StreamHandler>>,
}

impl Link {
    /// A node's end of its links, listening on `addr` (UDP).
    pub fn bind(tls: &NodeTls, addr: SocketAddr) -> Result<Arc<Link>, LinkError> {
        let base = crate::pqtls::link_provider();
        // Round 60: the post-quantum CA trusted beside the P-256 one (OSADA_PKI=pq-only: alone)
        let pq_only = tls.ca_pq.is_some() && std::env::var("OSADA_PKI").is_ok_and(|v| v.trim() == "pq-only");
        let mut cas = Vec::new();
        if !pq_only {
            cas.push(tls.ca.clone());
        }
        cas.extend(tls.ca_pq.clone());
        let cas = Arc::new(cas);
        // what this node shows: its post-quantum certificate (ML-DSA-87) once it has one
        let (my_cert, my_ca, my_key) = match (&tls.pq, &tls.ca_pq) {
            (Some(p), Some(ca)) => (p.cert.clone(), ca.clone(), p.key.clone_key()),
            _ => (tls.cert.clone(), tls.ca.clone(), tls.key.clone_key()),
        };
        // links it takes: osada's own key exchange with Classic McEliece first (pqkx.rs)
        let taking = match &tls.mce {
            Some(k) => {
                let mut p = (*base).clone();
                let g: &'static dyn rustls::crypto::SupportedKxGroup = Box::leak(Box::new(crate::pqkx::Taker(k.clone())));
                p.kx_groups.insert(0, g);
                Arc::new(p)
            }
            None => base.clone(),
        };

        // A dialer without a certificate gets through the handshake only to
        // be refused at its hello: this way a joining node (later) can reach
        // the CA's node on the same port.
        let verifier = Arc::new(ClusterClients { cas: cas.clone(), provider: base.clone() });
        let mut server = rustls::ServerConfig::builder_with_provider(taking)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(err)?
            .with_client_cert_verifier(verifier)
            .with_single_cert(vec![my_cert.clone(), my_ca.clone()], my_key.clone_key())
            .map_err(err)?;
        server.alpn_protocols = vec![ALPN.to_vec()];
        let routed_server = server.clone();

        // any node of the cluster: which one, its hello says and its certificate must name (D-U19)
        let client = client_tls(&base, &cas, &my_cert, &my_key)?;
        let routed_client = client.clone();

        let mut invite = rustls::ClientConfig::builder_with_provider(base.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(err)?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AnyCert { provider: base.clone() }))
            .with_client_auth_cert(vec![my_cert.clone()], my_key.clone_key())
            .map_err(err)?;
        invite.alpn_protocols = vec![ALPN.to_vec()];

        let mut transport = quinn::TransportConfig::default();
        transport.keep_alive_interval(Some(KEEP_ALIVE));
        transport.max_idle_timeout(Some(IDLE.try_into().map_err(err)?));
        transport.crypto_buffer_size(CRYPTO_BUFFER);
        // BBR: a bulk transfer over a slow line (home's uplink) does not fill the router's queue,
        // so the small answers beside it stay quick (load test 2026-11-17: Cubic, 66 → 306 ms)
        transport.congestion_controller_factory(Arc::new(quinn::congestion::BbrConfig::default()));
        let transport = Arc::new(transport);
        let mut server = quinn::ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(server).map_err(err)?));
        server.transport_config(transport.clone());
        let mut client = quinn::ClientConfig::new(Arc::new(QuicClientConfig::try_from(client).map_err(err)?));
        client.transport_config(transport.clone());
        let mut invite_client = quinn::ClientConfig::new(Arc::new(QuicClientConfig::try_from(invite).map_err(err)?));
        invite_client.transport_config(transport.clone());

        let mut endpoint = Endpoint::new(quinn::EndpointConfig::default(), Some(server), udp_socket(addr).map_err(err)?, Arc::new(quinn::TokioRuntime)).map_err(err)?;
        endpoint.set_default_client_config(client);

        // the routed endpoint (Round 26): the same certificates, packets through other nodes; no
        // path MTU discovery (its packets ride in the links' datagrams), longer idle (a path replaced)
        let router = Router::new(NodeId(tls.node.clone()));
        let mut rt = quinn::TransportConfig::default();
        rt.keep_alive_interval(Some(KEEP_ALIVE));
        rt.max_idle_timeout(Some(ROUTED_IDLE.try_into().map_err(err)?));
        rt.initial_mtu(1200);
        rt.crypto_buffer_size(CRYPTO_BUFFER);
        rt.mtu_discovery_config(None);
        rt.congestion_controller_factory(Arc::new(quinn::congestion::BbrConfig::default()));
        let rt = Arc::new(rt);
        let mut rserver = quinn::ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(routed_server).map_err(err)?));
        rserver.transport_config(rt.clone());
        let mut rclient = quinn::ClientConfig::new(Arc::new(QuicClientConfig::try_from(routed_client).map_err(err)?));
        rclient.transport_config(rt.clone());
        let socket: Arc<dyn quinn::AsyncUdpSocket> = Arc::new(VirtSocket::new(router.clone()));
        let mut overlay = Endpoint::new_with_abstract_socket(quinn::EndpointConfig::default(), Some(rserver), socket, Arc::new(quinn::TokioRuntime)).map_err(err)?;
        overlay.set_default_client_config(rclient);
        Ok(Arc::new_cyclic(|weak| Link {
            weak: weak.clone(),
            me: NodeId(tls.node.clone()),
            endpoint,
            routed: Mutex::new(BTreeMap::new()),
            routed_bulk: Mutex::new(BTreeMap::new()),
            bulk_dialing: Mutex::new(Default::default()),
            overlay,
            router,
            ca_pem: pem_of(&my_ca),
            ca_pq_pem: tls.ca_pq.as_ref().map(pem_of).unwrap_or_default(),
            invite_client,
            links: Mutex::new(BTreeMap::new()),
            pings: AtomicU64::new(0),
            joins: Mutex::new(None),
            calls: Mutex::new(None),
            inbox: Mutex::new(None),
            streams: Mutex::new(None),
            pq: Pq {
                base,
                cas,
                my_cert,
                my_key,
                transport,
                rtransport: rt,
                mce_public: tls.mce_public.clone(),
                dir: tls.dir.clone(),
                peer_keys: Mutex::new(BTreeMap::new()),
                dialers: Mutex::new(BTreeMap::new()),
                mce_links: AtomicU64::new(0),
            },
        }))
    }

    /// Whether this node takes joins (it holds the CA: [`Link::take_joins`]).
    pub fn takes_joins(&self) -> bool {
        self.joins.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// Dials a node waiting to join at `addr` (`osada join --listen`, [`wait_join`]): for a node
    /// that cannot reach this one (this one at home, behind NAT; that one an edge in the cloud).
    /// Shows it the CA; it answers with its join request, which is granted or refused as one that
    /// came in ([`Link::take_joins`]). The id of the node that joined.
    pub async fn invite(&self, addr: SocketAddr) -> Result<String, LinkError> {
        let handler = self.joins.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let handler = handler.ok_or_else(|| LinkError("this node takes no joins (it does not hold the CA)".into()))?;
        let connecting = self.endpoint.connect_with(self.invite_client.clone(), addr, "shelf-join").map_err(err)?;
        let conn = tokio::time::timeout(CONNECT, connecting).await.map_err(|_| LinkError("no answer".into()))?.map_err(err)?;
        let refuse = |why: String| {
            conn.close(REFUSED.into(), why.as_bytes());
            LinkError(why)
        };
        let (mut send, mut recv) = conn.open_bi().await.map_err(err)?;
        write_frame(&mut send, &Frame::Invite { by: self.me.0.clone(), ca_pem: self.ca_pem.clone() }).await?;
        let req = match tokio::time::timeout(IDLE, read_frame(&mut recv)).await {
            Ok(Ok(Frame::Join { node, token, public_key, ml_dsa_public, mce_sha256 })) => JoinRequest { node, token, public_key, ml_dsa_public, mce_sha256 },
            Ok(Ok(other)) => return Err(refuse(format!("expected a join request, got {other:?}"))),
            Ok(Err(e)) => return Err(e),
            Err(_) => return Err(refuse("nothing said".into())),
        };
        let grant = handler(req).map_err(&refuse)?;
        let node = grant.node.clone();
        write_frame(&mut send, &Frame::Joined { cert_pem: grant.cert_pem, ca_pem: grant.ca_pem, node: grant.node, by: self.me.0.clone(), ca_pq_pem: if grant.ca_pq_pem.is_empty() { self.ca_pq_pem.clone() } else { grant.ca_pq_pem }, pq_cert_pem: grant.pq_cert_pem }).await?;
        send.finish().map_err(err)?;
        // the new node closes the connection once it has the answer
        let _ = tokio::time::timeout(IDLE, conn.closed()).await;
        Ok(node)
    }

    /// From now on, nodes without a certificate may ask this one for one.
    pub fn take_joins(&self, handler: JoinHandler) {
        *self.joins.lock().unwrap_or_else(|e| e.into_inner()) = Some(handler);
    }

    /// From now on, calls from other nodes go to `handler`.
    pub fn take_calls(&self, handler: CallHandler) {
        *self.calls.lock().unwrap_or_else(|e| e.into_inner()) = Some(handler);
    }

    /// From now on, streams of a kind other nodes open go to `handler`.
    pub fn take_streams(&self, handler: StreamHandler) {
        *self.streams.lock().unwrap_or_else(|e| e.into_inner()) = Some(handler);
    }

    /// Opens a stream of `kind` to `peer` with `head`: the caller writes the bytes after it, reads the
    /// answer's head ([`read_head`]) and the bytes after that.
    pub async fn open_stream(&self, peer: &NodeId, kind: &str, head: serde_json::Value) -> Result<(SendStream, RecvStream), LinkError> {
        self.open_stream_as(peer, kind, head, BULK_KINDS.contains(&kind)).await
    }

    /// The same, saying whether it is bulk traffic (crate::overlay's classes): a stream of a kind
    /// not bulk in itself may be (an http request for a big file).
    pub async fn open_stream_as(&self, peer: &NodeId, kind: &str, head: serde_json::Value, bulk: bool) -> Result<(SendStream, RecvStream), LinkError> {
        let conn = if bulk { self.connection_bulk(peer) } else { self.connection(peer) };
        let conn = conn.ok_or_else(|| LinkError(format!("no link to {peer}")))?;
        let (mut send, recv) = conn.open_bi().await.map_err(err)?;
        write_frame(&mut send, &Frame::Stream { kind: kind.into(), head }).await?;
        Ok((send, recv))
    }

    /// From now on, messages from other nodes go to `inbox`.
    pub fn take_messages(&self, inbox: Inbox) {
        *self.inbox.lock().unwrap_or_else(|e| e.into_inner()) = Some(inbox);
    }

    /// Sends `bytes` to `peer` on a stream of its own, when there is a link
    /// (false when not). Whether it arrives, and in what order, is for the
    /// protocol above (replication sends again).
    pub fn send(&self, peer: &NodeId, bytes: Vec<u8>) -> bool {
        let Some(conn) = self.connection(peer) else { return false };
        tokio::spawn(async move {
            if let Ok(mut s) = conn.open_uni().await {
                if s.write_all(&bytes).await.is_ok() {
                    let _ = s.finish();
                }
            }
        });
        true
    }

    /// A request to `peer`, and its answer.
    pub async fn call(&self, peer: &NodeId, body: serde_json::Value) -> Result<serde_json::Value, LinkError> {
        let conn = self.connection(peer).ok_or_else(|| LinkError(format!("no link to {peer}")))?;
        let (mut send, mut recv) = conn.open_bi().await.map_err(err)?;
        write_frame(&mut send, &Frame::Call { body }).await?;
        send.finish().map_err(err)?;
        match tokio::time::timeout(CALL_TIMEOUT, read_frame(&mut recv)).await {
            Ok(Ok(Frame::Reply { body })) => Ok(body),
            Ok(Ok(other)) => Err(LinkError(format!("expected a reply, got {other:?}"))),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(LinkError(format!("{peer} did not answer"))),
        }
    }

    pub fn me(&self) -> &NodeId {
        &self.me
    }

    /// Links this node dialed with osada's McEliece key exchange since it started (Round 60).
    pub fn mce_links(&self) -> u64 {
        self.pq.mce_links.load(Ordering::Relaxed)
    }

    pub fn local_addr(&self) -> Result<SocketAddr, LinkError> {
        self.endpoint.local_addr().map_err(err)
    }

    /// Takes connections until the endpoint closes.
    pub fn spawn_accept(self: &Arc<Self>) {
        for routed in [false, true] {
            let link = self.clone();
            tokio::spawn(async move {
                let ep = if routed { link.overlay.clone() } else { link.endpoint.clone() };
                while let Some(incoming) = ep.accept().await {
                    // who has not said who it is yet: a few at a time, of one address and in all;
                    // under a flood only those that show the address is theirs (Round 66)
                    let from = incoming.remote_address().ip();
                    let asking = match Asking::of(from, routed) {
                        Err(true) if !incoming.remote_address_validated() => {
                            let _ = incoming.retry();
                            continue;
                        }
                        Err(_) => {
                            incoming.refuse();
                            continue;
                        }
                        Ok((_, n)) if n > ASKING / 4 && !routed && !incoming.remote_address_validated() => {
                            let _ = incoming.retry();
                            continue;
                        }
                        Ok((a, _)) => a,
                    };
                    let link = link.clone();
                    tokio::spawn(async move {
                        if let Err(e) = link.clone().accepted(incoming, routed, asking).await {
                            eprintln!("{}: refused a {}link: {e}", link.me, if routed { "routed " } else { "" });
                        }
                    });
                }
            });
        }
        self.router.spawn_announce();
    }

    async fn accepted(self: Arc<Self>, incoming: quinn::Incoming, routed: bool, asking: Asking) -> Result<(), LinkError> {
        let conn = tokio::time::timeout(IDLE, incoming).await.map_err(|_| LinkError("no handshake in time".into()))?.map_err(err)?;
        let refuse = |why: String| {
            conn.close(REFUSED.into(), why.as_bytes());
            LinkError(why)
        };
        let (mut send, mut recv) = tokio::time::timeout(IDLE, conn.accept_bi())
            .await
            .map_err(|_| refuse("nothing said".into()))?
            .map_err(err)?;
        // whoever it is says it in a few words, soon
        let first = tokio::time::timeout(IDLE, read_frame_of(&mut recv, FIRST_FRAME))
            .await
            .map_err(|_| refuse("not said in time".into()))?
            .map_err(|e| refuse(e.0))?;
        let node = match (peer_cert(&conn), first) {
            (Some(cert), Frame::Hello { node, .. }) => {
                if let Err(e) = names(&cert, &node) {
                    return Err(refuse(format!("says it is {node:?}, its certificate does not: {e}")));
                }
                if node == self.me.0 {
                    return Err(refuse("a link to myself".into()));
                }
                node
            }
            (None, Frame::Join { .. }) if routed => return Err(refuse("no joins through other nodes".into())),
            (None, Frame::Join { node, token, public_key, ml_dsa_public, mce_sha256 }) => {
                let handler = self.joins.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let req = JoinRequest { node: node.clone(), token, public_key, ml_dsa_public, mce_sha256 };
                let grant = match handler {
                    Some(h) => JoinGrant { by: self.me.0.clone(), ..h(req).map_err(&refuse)? },
                    // a node that reaches only this one (a private network behind it): the join goes
                    // on to the node that takes joins, over this node's link to it
                    None => self.pass_join(req).await.map_err(&refuse)?,
                };
                let ca_pq_pem = if grant.ca_pq_pem.is_empty() { self.ca_pq_pem.clone() } else { grant.ca_pq_pem };
                write_frame(&mut send, &Frame::Joined { cert_pem: grant.cert_pem, ca_pem: grant.ca_pem, node: grant.node, by: grant.by, ca_pq_pem, pq_cert_pem: grant.pq_cert_pem }).await?;
                send.finish().map_err(err)?;
                // The new node closes the connection once it has the answer.
                let _ = tokio::time::timeout(IDLE, conn.closed()).await;
                return Ok(());
            }
            (None, _) => return Err(refuse("no certificate from the cluster".into())),
            (Some(_), _) => return Err(refuse("the first frame was no hello".into())),
        };
        write_frame(&mut send, &Frame::Hello { node: self.me.0.clone(), version: crate::VERSION.into() }).await?;
        send.finish().map_err(err)?;
        let peer = NodeId(node);
        drop(asking);
        if self.register(peer.clone(), conn.clone(), peer.clone(), routed) {
            self.after_hello(&peer, &conn, routed, false, false);
            self.serve(peer, conn, routed).await;
        }
        Ok(())
    }

    /// Dials `peer` at `addr`, unless a link to it is up already.
    pub async fn dial(self: &Arc<Self>, peer: &NodeId, addr: SocketAddr) -> Result<(), LinkError> {
        if self.direct(peer).is_some() {
            return Ok(());
        }
        self.dial_at(Some(peer), addr).await.map(|_| ())
    }

    /// Reaches `peer` through other nodes (Round 26, crate::overlay), unless a routed link to it is
    /// up already or there is no path.
    pub async fn dial_routed(self: &Arc<Self>, peer: &NodeId) -> Result<(), LinkError> {
        self.dial_routed_class(peer, crate::overlay::REST).await
    }

    /// The same for a class of traffic (bulk: a connection of its own, its packets on bulk's path).
    pub async fn dial_routed_class(self: &Arc<Self>, peer: &NodeId, class: u8) -> Result<(), LinkError> {
        if live(self.routed_map(class), peer).is_some() {
            return Ok(());
        }
        self.routed_connect(peer, class).await
    }

    async fn routed_connect(self: &Arc<Self>, peer: &NodeId, class: u8) -> Result<(), LinkError> {
        if self.router.next_hop_class(peer, class).is_none() {
            return Err(LinkError(format!("no path to {peer}")));
        }
        let at = crate::overlay::addr_of_class(crate::overlay::hash(peer), class);
        if let Some(key) = self.peer_key(peer) {
            let connecting = self.overlay.connect_with(self.dialer(&key, true)?, at, &peer.0).map_err(err)?;
            match tokio::time::timeout(CONNECT, connecting).await {
                Ok(Ok(conn)) => return self.hello(conn, Some(peer), true, true).await.map(|_| ()),
                Ok(Err(quinn::ConnectionError::TimedOut)) | Err(_) => return Err(LinkError("no answer through the path".into())),
                Ok(Err(e)) if key_refused(&e) => {
                    eprintln!("{}: dialing {peer} (routed) with McEliece: {e}; its key is fetched again", self.me);
                    self.forget_peer_key(peer);
                }
                Ok(Err(e)) => eprintln!("{}: dialing {peer} (routed) with McEliece: {e}; dialed without it", self.me),
            }
        }
        let connecting = self.overlay.connect(at, &peer.0).map_err(err)?;
        let conn = tokio::time::timeout(CONNECT, connecting).await.map_err(|_| LinkError("no answer through the path".into()))?.map_err(err)?;
        self.hello(conn, Some(peer), true, false).await.map(|_| ())
    }

    /// A client configuration that dials with `key`, the other's McEliece key.
    fn dialer(&self, key: &crate::pqkx::PeerKey, routed: bool) -> Result<quinn::ClientConfig, LinkError> {
        let id = (key.sha256(), routed);
        if let Some(c) = self.pq.dialers.lock().unwrap_or_else(|e| e.into_inner()).get(&id) {
            return Ok(c.clone());
        }
        let mut p = (*self.pq.base).clone();
        let g: &'static dyn rustls::crypto::SupportedKxGroup = Box::leak(Box::new(crate::pqkx::Dialer(key.clone())));
        p.kx_groups.insert(0, g);
        let tls = client_tls(&Arc::new(p), &self.pq.cas, &self.pq.my_cert, &self.pq.my_key)?;
        let mut c = quinn::ClientConfig::new(Arc::new(QuicClientConfig::try_from(tls).map_err(err)?));
        c.transport_config(if routed { self.pq.rtransport.clone() } else { self.pq.transport.clone() });
        self.pq.dialers.lock().unwrap_or_else(|e| e.into_inner()).insert(id, c.clone());
        Ok(c)
    }

    fn peer_key_file(&self, peer: &NodeId) -> Option<std::path::PathBuf> {
        crate::pki::valid_node_name(&peer.0).then_some(())?;
        Some(self.pq.dir.as_ref()?.join("tls/peers").join(format!("{}.mce", peer.0)))
    }

    /// `peer`'s McEliece key, when this node knows it.
    fn peer_key(&self, peer: &NodeId) -> Option<crate::pqkx::PeerKey> {
        if let Some(k) = self.pq.peer_keys.lock().unwrap_or_else(|e| e.into_inner()).get(peer) {
            return Some(k.clone());
        }
        let k = crate::pqkx::PeerKey::new(&std::fs::read(self.peer_key_file(peer)?).ok()?)?;
        self.pq.peer_keys.lock().unwrap_or_else(|e| e.into_inner()).insert(peer.clone(), k.clone());
        Some(k)
    }

    fn forget_peer_key(&self, peer: &NodeId) {
        self.pq.peer_keys.lock().unwrap_or_else(|e| e.into_inner()).remove(peer);
        if let Some(f) = self.peer_key_file(peer) {
            let _ = std::fs::remove_file(f);
        }
    }

    /// After the hellos (Round 60): a node whose certificate names a McEliece key this one does not
    /// know yet: fetched over the link, checked against the certificate, kept; and a link this
    /// node dialed without it is dialed again with it (the new link replaces the old one).
    fn after_hello(self: &Arc<Self>, peer: &NodeId, conn: &Connection, routed: bool, dialer: bool, mce: bool) {
        if mce {
            self.pq.mce_links.fetch_add(1, Ordering::Relaxed);
            println!("{}: link to {peer}{}: X25519 + ML-KEM-1024 + Classic McEliece", self.me, if routed { " (routed)" } else { "" });
        }
        let Some(want) = peer_cert(conn).and_then(|c| crate::pqpki::mce_sha256_of(c.as_ref())) else { return };
        if self.pq.dir.is_none() {
            return;
        }
        let (link, peer, addr) = (self.clone(), peer.clone(), conn.remote_address());
        tokio::spawn(async move {
            // only just fetched: a link dialed with the key known and without it fell back (a
            // transport error, link.rs dial_at); dialing it again would go round
            if link.peer_key(&peer).map(|k| k.sha256()) == Some(want) {
                return;
            }
            if let Err(e) = link.fetch_peer_key(&peer, &want).await {
                eprintln!("{}: {peer}'s McEliece key: {e}", link.me);
                return;
            }
            if dialer && !mce {
                let r = if routed { link.routed_connect(&peer, crate::overlay::class_of(&addr)).await } else { link.dial_at(Some(&peer), addr).await.map(|_| ()) };
                if let Err(e) = r {
                    eprintln!("{}: dialing {peer} again with McEliece: {e}", link.me);
                }
            }
        });
    }

    async fn fetch_peer_key(&self, peer: &NodeId, want: &[u8; 32]) -> Result<(), LinkError> {
        let (mut send, mut recv) = self.open_stream(peer, "mce-key", serde_json::json!({})).await?;
        let _ = send.finish();
        let head = tokio::time::timeout(CALL_TIMEOUT, read_head(&mut recv)).await.map_err(|_| LinkError("no answer".into()))??;
        if head["bytes"].as_u64() != Some(crate::pqkx::MCE_PUBLIC_BYTES as u64) {
            return Err(LinkError(format!("an answer of {} bytes", head["bytes"])));
        }
        let mut b = vec![0u8; crate::pqkx::MCE_PUBLIC_BYTES];
        tokio::time::timeout(Duration::from_secs(60), recv.read_exact(&mut b)).await.map_err(|_| LinkError("too slow".into()))?.map_err(err)?;
        let key = crate::pqkx::PeerKey::new(&b).ok_or_else(|| LinkError("not a McEliece key".into()))?;
        if &key.sha256() != want {
            return Err(LinkError("not the key its certificate names".into()));
        }
        if let Some(f) = self.peer_key_file(peer) {
            std::fs::create_dir_all(f.parent().expect("a folder")).map_err(err)?;
            let tmp = f.with_extension("tmp");
            std::fs::write(&tmp, &b).and_then(|()| std::fs::rename(&tmp, &f)).map_err(err)?;
        }
        self.pq.peer_keys.lock().unwrap_or_else(|e| e.into_inner()).insert(peer.clone(), key);
        println!("{}: {peer}'s McEliece key fetched and checked against its certificate", self.me);
        Ok(())
    }

    /// Dials whichever node of the cluster is at `addr` (D-U19: ids are
    /// GUIDs a dialer does not always know); the node it is.
    pub async fn dial_any(self: &Arc<Self>, addr: SocketAddr) -> Result<NodeId, LinkError> {
        self.dial_at(None, addr).await
    }

    async fn dial_at(self: &Arc<Self>, expect: Option<&NodeId>, addr: SocketAddr) -> Result<NodeId, LinkError> {
        let sni = expect.map_or("shelf-node", |p| p.0.as_str());
        // Round 60: with the other's McEliece key, osada's own key exchange (pqkx.rs)
        if let Some((p, key)) = expect.and_then(|p| self.peer_key(p).map(|k| (p, k))) {
            match self.endpoint.connect_with(self.dialer(&key, false)?, addr, sni).map_err(err)?.await {
                Ok(conn) => return self.hello(conn, expect, false, true).await,
                Err(quinn::ConnectionError::TimedOut) => return Err(LinkError("timed out".into())),
                Err(e) if key_refused(&e) => {
                    eprintln!("{}: dialing {p} with McEliece: {e}; its key is fetched again", self.me);
                    self.forget_peer_key(p);
                }
                Err(e) => eprintln!("{}: dialing {p} with McEliece: {e}; dialed without it", self.me),
            }
        }
        let conn = self.endpoint.connect(addr, sni).map_err(err)?.await.map_err(err)?;
        self.hello(conn, expect, false, false).await
    }

    /// The dialer's side of the hellos on a new connection; the link kept when all is well.
    async fn hello(self: &Arc<Self>, conn: Connection, expect: Option<&NodeId>, routed: bool, mce: bool) -> Result<NodeId, LinkError> {
        let refuse = |why: String| {
            conn.close(REFUSED.into(), why.as_bytes());
            LinkError(why)
        };
        let (mut send, mut recv) = conn.open_bi().await.map_err(err)?;
        write_frame(&mut send, &Frame::Hello { node: self.me.0.clone(), version: crate::VERSION.into() }).await?;
        send.finish().map_err(err)?;
        let node = match read_frame(&mut recv).await? {
            Frame::Hello { node, .. } => node,
            other => return Err(refuse(format!("expected a hello, got {other:?}"))),
        };
        // the CA signed its certificate (ClusterCa); it must name the node the hello says
        match peer_cert(&conn) {
            Some(cert) => names(&cert, &node).map_err(|e| refuse(format!("says it is {node:?}, its certificate does not: {e}")))?,
            None => return Err(refuse("no certificate".into())),
        }
        if let Some(p) = expect.filter(|p| p.0 != node) {
            return Err(refuse(format!("expected {p}, {node} answered")));
        }
        if node == self.me.0 {
            return Err(refuse("a link to myself".into()));
        }
        let peer = NodeId(node);
        if self.register(peer.clone(), conn.clone(), self.me.clone(), routed) {
            self.after_hello(&peer, &conn, routed, true, mce);
            let link = self.clone();
            let peer = peer.clone();
            tokio::spawn(async move { link.serve(peer, conn, routed).await });
        }
        Ok(peer)
    }

    /// Dials `peer` whenever there is no link to it, for as long as the
    /// node runs: what the node at home does towards the public one.
    pub fn spawn_keep_dialing(self: &Arc<Self>, peer: NodeId, addr: SocketAddr) {
        self.spawn_keep_dialing_at(Some(peer), addr)
    }

    /// The same; without `peer`, whichever node of the cluster answers at
    /// `addr` (its id known from the first link on).
    pub fn spawn_keep_dialing_at(self: &Arc<Self>, peer: Option<NodeId>, addr: SocketAddr) {
        let link = self.clone();
        tokio::spawn(async move {
            let mut wait = Duration::from_millis(500);
            let mut known = peer;
            loop {
                let r = match &known {
                    Some(p) => link.dial(p, addr).await,
                    None => link.dial_any(addr).await.map(|p| known = Some(p)),
                };
                match r {
                    Ok(()) => wait = Duration::from_millis(500),
                    Err(e) => {
                        let who = known.as_ref().map_or_else(|| "a node".to_string(), |p| p.to_string());
                        eprintln!("{}: dialing {who} at {addr}: {e}", link.me);
                        wait = (wait * 2).min(Duration::from_secs(30));
                    }
                }
                tokio::time::sleep(wait).await;
            }
        });
    }

    /// Keeps `conn` as the link to `peer`, or closes it when the one there
    /// is to stay. Both ends decide alike: the connection dialed by the node
    /// whose name sorts first stays; between two dialed by the same node, the
    /// newer.
    /// The routed links of a class of traffic.
    fn routed_map(&self, class: u8) -> &Mutex<BTreeMap<NodeId, Live>> {
        if class == crate::overlay::BULK { &self.routed_bulk } else { &self.routed }
    }

    /// Where a connection is kept: direct, or routed by its class (its virtual port).
    fn map_of(&self, conn: &Connection, routed: bool) -> &Mutex<BTreeMap<NodeId, Live>> {
        if routed { self.routed_map(crate::overlay::class_of(&conn.remote_address())) } else { &self.links }
    }

    fn register(&self, peer: NodeId, conn: Connection, dialer: NodeId, routed: bool) -> bool {
        let mut links = self.map_of(&conn, routed).lock().unwrap_or_else(|e| e.into_inner());
        let first = (&self.me).min(&peer).clone();
        if let Some(old) = links.get(&peer) {
            if old.conn.close_reason().is_none() {
                if old.dialer == first && dialer != first {
                    conn.close(DUPLICATE.into(), b"duplicate link");
                    return false;
                }
                old.conn.close(DUPLICATE.into(), b"duplicate link");
            }
        }
        links.insert(peer.clone(), Live { conn: conn.clone(), dialer });
        drop(links);
        if !routed {
            self.router.neighbor_up(&peer, conn);
        }
        true
    }

    /// The link to `peer`: the direct one, unless the cheapest path goes through others (a link
    /// set to backup or off, Round 26) and a routed one is up; else whichever is up.
    fn connection(&self, peer: &NodeId) -> Option<Connection> {
        let (d, r) = (live(&self.links, peer), live(&self.routed, peer));
        match (d, r) {
            (Some(d), Some(r)) => Some(if self.router.next_hop(peer).is_some_and(|h| h != *peer) { r } else { d }),
            (d, r) => d.or(r),
        }
    }

    /// The link for bulk traffic to `peer`: as the rest while bulk's path is the same; else the
    /// direct link when bulk's next hop is `peer` itself, else a bulk routed link (dialed now when
    /// there is none; until it is up, the rest's).
    fn connection_bulk(&self, peer: &NodeId) -> Option<Connection> {
        if !self.router.bulk_differs(peer) {
            return self.connection(peer);
        }
        let hop = self.router.next_hop_class(peer, crate::overlay::BULK);
        if hop.as_ref() == Some(peer) {
            if let Some(d) = live(&self.links, peer) {
                return Some(d);
            }
        }
        if let Some(b) = live(&self.routed_bulk, peer) {
            return Some(b);
        }
        let me = self.weak.upgrade();
        if let (true, Some(link)) = (hop.is_some(), me) {
            if !link.bulk_dialing.lock().unwrap_or_else(|e| e.into_inner()).insert(peer.clone()) {
                return self.connection(peer);
            }
            let p = peer.clone();
            tokio::spawn(async move {
                if let Err(e) = link.dial_routed_class(&p, crate::overlay::BULK).await {
                    eprintln!("{}: a bulk link to {p}: {e}", link.me);
                }
                link.bulk_dialing.lock().unwrap_or_else(|e| e.into_inner()).remove(&p);
            });
        }
        self.connection(peer)
    }

    fn direct(&self, peer: &NodeId) -> Option<Connection> {
        live(&self.links, peer)
    }

    /// The nodes there is a direct link to.
    pub fn direct_peers(&self) -> Vec<NodeId> {
        let links = self.links.lock().unwrap_or_else(|e| e.into_inner());
        links.iter().filter(|(_, l)| l.conn.close_reason().is_none()).map(|(p, _)| p.clone()).collect()
    }

    /// The nodes there is a routed link to (Round 26), with its round trip.
    pub fn routed_peers(&self) -> Vec<(NodeId, Duration)> {
        let links = self.routed.lock().unwrap_or_else(|e| e.into_inner());
        links.iter().filter(|(_, l)| l.conn.close_reason().is_none()).map(|(p, l)| (p.clone(), l.conn.rtt())).collect()
    }

    /// The nodes there is a bulk routed link to, with its round trip.
    pub fn routed_bulk_peers(&self) -> Vec<(NodeId, Duration)> {
        let links = self.routed_bulk.lock().unwrap_or_else(|e| e.into_inner());
        links.iter().filter(|(_, l)| l.conn.close_reason().is_none()).map(|(p, l)| (p.clone(), l.conn.rtt())).collect()
    }

    /// Closes the direct link to `peer` (node control set it off), or the routed ones (a direct
    /// link carries it now).
    pub fn drop_link(&self, peer: &NodeId, routed: bool) {
        if routed {
            if let Some(c) = live(&self.routed_bulk, peer) {
                c.close(DUPLICATE.into(), b"not wanted");
            }
        }
        if let Some(c) = live(if routed { &self.routed } else { &self.links }, peer) {
            c.close(DUPLICATE.into(), b"not wanted");
        }
    }

    /// A bulk routed link no longer needed (bulk's path is the rest's again) is closed.
    pub fn drop_unneeded_bulk(&self) {
        let peers: Vec<NodeId> = self.routed_bulk_peers().into_iter().map(|(p, _)| p).collect();
        for p in peers {
            let direct_ok = self.router.next_hop_class(&p, crate::overlay::BULK).as_ref() == Some(&p) && live(&self.links, &p).is_some();
            if !self.router.bulk_differs(&p) || direct_ok {
                if let Some(c) = live(&self.routed_bulk, &p) {
                    c.close(DUPLICATE.into(), b"not wanted");
                }
            }
        }
    }

    /// Each live link as QUIC counts it (D-U34): the bytes sent and received on its connection, and
    /// its path's round-trip time.
    pub fn counters(&self) -> Vec<(NodeId, u64, u64, Duration)> {
        let links = self.links.lock().unwrap_or_else(|e| e.into_inner());
        links
            .iter()
            .filter(|(_, l)| l.conn.close_reason().is_none())
            .map(|(p, l)| {
                let s = l.conn.stats();
                (p.clone(), s.udp_tx.bytes, s.udp_rx.bytes, s.path.rtt)
            })
            .collect()
    }

    /// Where a peer's link comes from, as this node sees it (behind NAT: its router's address).
    pub fn remote_of(&self, peer: &NodeId) -> Option<std::net::SocketAddr> {
        self.direct(peer).map(|c| c.remote_address())
    }

    /// The nodes there is a live link to, direct or routed.
    pub fn peers(&self) -> Vec<NodeId> {
        let mut v = self.direct_peers();
        v.extend(self.routed_peers().into_iter().map(|(p, _)| p));
        v.sort();
        v.dedup();
        v
    }

    /// Answers what the other side opens on `conn`, until it closes.
    async fn serve(self: Arc<Self>, peer: NodeId, conn: Connection, routed: bool) {
        loop {
            tokio::select! {
                dg = conn.read_datagram(), if !routed => {
                    let Ok(b) = dg else { break };
                    self.router.packet_in(&peer, b);
                }
                bi = conn.accept_bi() => {
                    let Ok((send, recv)) = bi else { break };
                    let (link, peer) = (self.clone(), peer.clone());
                    tokio::spawn(async move { link.answer(&peer, send, recv).await });
                }
                uni = conn.accept_uni() => {
                    let Ok(mut recv) = uni else { break };
                    let inbox = self.inbox.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    let peer = peer.clone();
                    tokio::spawn(async move {
                        if let (Some(inbox), Ok(bytes)) = (inbox, recv.read_to_end(MAX_MESSAGE).await) {
                            let _ = inbox.send((peer, bytes));
                        }
                    });
                }
            }
        }
        let mut links = self.map_of(&conn, routed).lock().unwrap_or_else(|e| e.into_inner());
        if links.get(&peer).is_some_and(|l| l.conn.stable_id() == conn.stable_id()) {
            links.remove(&peer);
        }
        drop(links);
        if !routed {
            self.router.neighbor_down(&peer, conn.stable_id());
        }
    }

    async fn answer(&self, peer: &NodeId, mut send: SendStream, mut recv: RecvStream) {
        let reply = match read_frame(&mut recv).await {
            Ok(Frame::Stream { kind, .. }) if kind == "mce-key" => {
                match &self.pq.mce_public {
                    Some(pk) => {
                        if write_head(&mut send, serde_json::json!({ "bytes": pk.len() })).await.is_ok() && send.write_all(pk).await.is_ok() {
                            let _ = send.finish();
                        }
                    }
                    None => {
                        let _ = send.reset(REFUSED.into());
                    }
                }
                return;
            }
            Ok(Frame::Stream { kind, head }) => {
                let handler = self.streams.lock().unwrap_or_else(|e| e.into_inner()).clone();
                match handler {
                    Some(h) => h(peer.clone(), kind, head, send, recv).await,
                    None => {
                        let _ = send.reset(REFUSED.into());
                    }
                }
                return;
            }
            Ok(Frame::Tunnel) => {
                let _keep = send;
                self.router.clone().serve_tunnel(peer.clone(), recv).await;
                return;
            }
            Ok(Frame::Lsa { lsa }) => {
                self.router.lsa_in(peer, lsa);
                return;
            }
            Ok(Frame::Ping { n }) => Frame::Pong { n },
            Ok(Frame::Call { body }) if body.get("osada_takes_joins").is_some() => {
                Frame::Reply { body: serde_json::json!({ "takes_joins": self.takes_joins() }) }
            }
            Ok(Frame::Call { body }) if body.get("osada_join").is_some() => Frame::Reply { body: self.passed_join(peer, &body["osada_join"]) },
            Ok(Frame::Call { body }) => {
                let handler = self.calls.lock().unwrap_or_else(|e| e.into_inner()).clone();
                match handler {
                    Some(h) => Frame::Reply { body: h(peer, body) },
                    None => return,
                }
            }
            _ => return,
        };
        if write_frame(&mut send, &reply).await.is_ok() {
            let _ = send.finish();
        }
    }

    /// A join that came to this node, which takes none: to the node that does, among those there is
    /// a link to (direct or routed), and its answer back. The token is checked there as ever.
    async fn pass_join(&self, req: JoinRequest) -> Result<JoinGrant, String> {
        for p in self.peers() {
            match self.call(&p, serde_json::json!({ "osada_takes_joins": true })).await {
                Ok(v) if v["takes_joins"] == serde_json::json!(true) => {}
                _ => continue,
            }
            let body = serde_json::json!({ "osada_join": { "node": req.node, "token": req.token, "public_key": req.public_key, "ml_dsa_public": req.ml_dsa_public, "mce_sha256": req.mce_sha256 } });
            let v = self.call(&p, body).await.map_err(|e| format!("passing the join on to {p}: {e}"))?;
            if let Some(e) = v["error"].as_str() {
                println!("{}: the join of {:?} passed on to {p}: refused: {e}", self.me, req.node);
                return Err(e.to_string());
            }
            let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
            println!("{}: the join of {:?} passed on to {p}: let in", self.me, req.node);
            return Ok(JoinGrant { cert_pem: s("cert_pem"), ca_pem: s("ca_pem"), node: s("node"), by: s("by"), ca_pq_pem: s("ca_pq_pem"), pq_cert_pem: s("pq_cert_pem") });
        }
        Err("this node takes no joins, and no node it has a link to does".into())
    }

    /// A join another node of the cluster passes on ([`Link::pass_join`]).
    fn passed_join(&self, from: &NodeId, j: &serde_json::Value) -> serde_json::Value {
        let handler = self.joins.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let Some(handler) = handler else { return serde_json::json!({ "error": "this node takes no joins" }) };
        let s = |k: &str| j[k].as_str().unwrap_or_default().to_string();
        match handler(JoinRequest { node: s("node"), token: s("token"), public_key: s("public_key"), ml_dsa_public: s("ml_dsa_public"), mce_sha256: s("mce_sha256") }) {
            Ok(g) => {
                println!("{}: a join passed on by {from}", self.me);
                serde_json::json!({ "cert_pem": g.cert_pem, "ca_pem": g.ca_pem, "node": g.node, "by": self.me.0, "ca_pq_pem": if g.ca_pq_pem.is_empty() { &self.ca_pq_pem } else { &g.ca_pq_pem }, "pq_cert_pem": g.pq_cert_pem })
            }
            Err(e) => serde_json::json!({ "error": e }),
        }
    }

    /// A round trip to `peer` over its link.
    pub async fn ping(&self, peer: &NodeId) -> Result<Duration, LinkError> {
        let conn = self.connection(peer).ok_or_else(|| LinkError(format!("no link to {peer}")))?;
        let n = self.pings.fetch_add(1, Ordering::Relaxed);
        let start = Instant::now();
        let (mut send, mut recv) = conn.open_bi().await.map_err(err)?;
        write_frame(&mut send, &Frame::Ping { n }).await?;
        send.finish().map_err(err)?;
        match read_frame(&mut recv).await? {
            Frame::Pong { n: m } if m == n => Ok(start.elapsed()),
            other => Err(LinkError(format!("expected pong {n}, got {other:?}"))),
        }
    }

    /// Closes every link and stops listening.
    pub fn close(&self) {
        self.overlay.close(0u32.into(), b"node stopping");
        self.endpoint.close(0u32.into(), b"node stopping");
    }

    /// The same, and waits (up to a second) until the peers were told: they know at once that
    /// this node is gone, instead of when the link times out (an edge then answers from its copies).
    pub async fn close_and_wait(&self) {
        self.close();
        let _ = tokio::time::timeout(Duration::from_secs(1), self.endpoint.wait_idle()).await;
    }
}

/// As a node without a certificate: asks `peer` at `addr` for one (§6.2),
/// trusting it only if its certificate comes from the CA whose fingerprint
/// the token carries.
pub async fn request_join(
    addr: SocketAddr,
    ca_fingerprint: &str,
    req: JoinRequest,
) -> Result<JoinGrant, LinkError> {
    let fingerprint: [u8; 32] = hex::decode(ca_fingerprint)
        .ok()
        .and_then(|v| v.try_into().ok())
        .ok_or_else(|| LinkError("not a CA fingerprint".into()))?;
    let provider = crate::pqtls::link_provider();
    let mut client = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(err)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(PinnedCa { fingerprint, provider }))
        .with_no_client_auth();
    client.alpn_protocols = vec![ALPN.to_vec()];
    let client = quinn::ClientConfig::new(Arc::new(QuicClientConfig::try_from(client).map_err(err)?));
    let local: SocketAddr = if addr.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }.parse().expect("an address");
    let endpoint = Endpoint::client(local).map_err(err)?;
    let conn = endpoint.connect_with(client, addr, "shelf-node").map_err(err)?.await.map_err(err)?;
    let (mut send, mut recv) = conn.open_bi().await.map_err(err)?;
    write_frame(&mut send, &Frame::Join { node: req.node, token: req.token, public_key: req.public_key, ml_dsa_public: req.ml_dsa_public, mce_sha256: req.mce_sha256 }).await?;
    send.finish().map_err(err)?;
    let answer = read_frame(&mut recv).await;
    let why = match conn.close_reason() {
        Some(quinn::ConnectionError::ApplicationClosed(c)) => String::from_utf8_lossy(&c.reason).into_owned(),
        _ => String::new(),
    };
    conn.close(0u32.into(), b"thanks");
    endpoint.wait_idle().await;
    match answer {
        Ok(Frame::Joined { cert_pem, ca_pem, node, by, ca_pq_pem, pq_cert_pem }) => {
            if !token_ca(ca_fingerprint, &ca_pem, &ca_pq_pem) {
                return Err(LinkError("the CA sent is not the token's".into()));
            }
            Ok(JoinGrant { cert_pem, ca_pem, node, by, ca_pq_pem, pq_cert_pem })
        }
        Ok(other) => Err(LinkError(format!("unexpected answer {other:?}"))),
        Err(e) if !why.is_empty() => Err(LinkError(format!("refused: {why} ({e})"))),
        Err(e) => Err(e),
    }
}

/// As a node without a certificate: waits at `listen` (UDP) for the cluster's CA node to dial
/// ([`Link::invite`]; it was told this node's address with the token), and asks it for a
/// certificate there: the join the other way round, for a node the CA's node can reach but not
/// the reverse (an edge in the cloud, home behind NAT). The dialer is trusted once it shows the
/// CA whose fingerprint the token carries and a certificate that CA signed for it; only then is
/// the token's secret sent. Dialers that are not are refused, and the wait goes on.
pub async fn wait_join(listen: SocketAddr, ca_fingerprint: &str, req: JoinRequest) -> Result<JoinGrant, LinkError> {
    let provider = crate::pqtls::link_provider();
    let me = rcgen::generate_simple_self_signed(vec!["shelf-join".to_string()]).map_err(err)?;
    let key = rustls::pki_types::PrivateKeyDer::Pkcs8(me.key_pair.serialize_der().into());
    let mut server = rustls::ServerConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(err)?
        .with_client_cert_verifier(Arc::new(AnyCert { provider: provider.clone() }))
        .with_single_cert(vec![me.cert.der().clone()], key)
        .map_err(err)?;
    server.alpn_protocols = vec![ALPN.to_vec()];
    let mut transport = quinn::TransportConfig::default();
    transport.max_idle_timeout(Some(IDLE.try_into().map_err(err)?));
    let mut server = quinn::ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(server).map_err(err)?));
    server.transport_config(Arc::new(transport));
    let endpoint = Endpoint::server(server, listen).map_err(|e| LinkError(format!("listening on {listen}: {e}")))?;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Result<JoinGrant, LinkError>>();
    let fp = ca_fingerprint.to_string();
    let result = loop {
        tokio::select! {
            incoming = endpoint.accept() => {
                let Some(incoming) = incoming else { break Err(LinkError("stopped listening".into())) };
                let (tx, fp, req, provider) = (tx.clone(), fp.clone(), req.clone(), provider.clone());
                tokio::spawn(async move {
                    let from = incoming.remote_address();
                    match answer_invite(incoming, &fp, req, &provider).await {
                        Ok(grant) => { let _ = tx.send(Ok(grant)); }
                        // the cluster itself said no (a used or expired token): no use waiting on
                        Err(Invite::Refused(why)) => { let _ = tx.send(Err(LinkError(format!("refused by the cluster: {why}")))); }
                        Err(Invite::Stranger(why)) => eprintln!("join: {from} dialed, not the token's cluster: {why}"),
                        // the cluster's node dialing as to a node (before it invites), scanners
                        Err(Invite::Handshake) => {}
                    }
                });
            }
            Some(r) = rx.recv() => break r,
        }
    };
    // the answer's connection closes cleanly; a stranger's still open does not hold this up
    let _ = tokio::time::timeout(Duration::from_secs(5), endpoint.wait_idle()).await;
    endpoint.close(0u32.into(), b"joined");
    result
}

enum Invite {
    /// The token's cluster, which refused the join.
    Refused(String),
    /// Not the token's cluster, or no proper invitation.
    Stranger(String),
    /// No TLS handshake.
    Handshake,
}

async fn answer_invite(incoming: quinn::Incoming, fp: &str, req: JoinRequest, provider: &rustls::crypto::CryptoProvider) -> Result<JoinGrant, Invite> {
    use rustls::pki_types::pem::PemObject;
    let stranger = |e: String| Invite::Stranger(e);
    let conn = incoming.await.map_err(|_| Invite::Handshake)?;
    let refuse = |why: String| {
        conn.close(REFUSED.into(), why.as_bytes());
        Invite::Stranger(why)
    };
    let (mut send, mut recv) = match tokio::time::timeout(IDLE, conn.accept_bi()).await {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => return Err(stranger(e.to_string())),
        Err(_) => return Err(refuse("nothing said".into())),
    };
    let (by, ca_pem) = match tokio::time::timeout(IDLE, read_frame(&mut recv)).await {
        Ok(Ok(Frame::Invite { by, ca_pem })) => (by, ca_pem),
        Ok(Ok(_)) => return Err(refuse("this node waits to join a cluster; it takes no links".into())),
        Ok(Err(e)) => return Err(refuse(e.0)),
        Err(_) => return Err(refuse("nothing said".into())),
    };
    // the token's CA, and a certificate of the dialer's that it signed
    if crate::pki::fingerprint(&ca_pem).ok().as_deref() != Some(fp) {
        return Err(refuse("the CA shown is not the token's".into()));
    }
    let ca = CertificateDer::from_pem_slice(ca_pem.as_bytes()).map_err(|e| refuse(e.to_string()))?;
    let cert = peer_cert(&conn).ok_or_else(|| refuse("no certificate".into()))?;
    let now = rustls::pki_types::UnixTime::now();
    chain_to(&ca, &cert, provider, now, webpki::KeyUsage::client_auth()).map_err(|e| refuse(e.to_string()))?;
    names(&cert, &by).map_err(|e| refuse(format!("says it is {by:?}, its certificate does not: {e}")))?;
    write_frame(&mut send, &Frame::Join { node: req.node, token: req.token, public_key: req.public_key, ml_dsa_public: req.ml_dsa_public, mce_sha256: req.mce_sha256 })
        .await
        .map_err(|e| stranger(e.0))?;
    let _ = send.finish();
    let answer = tokio::time::timeout(IDLE, read_frame(&mut recv)).await;
    let why = match conn.close_reason() {
        Some(quinn::ConnectionError::ApplicationClosed(c)) => String::from_utf8_lossy(&c.reason).into_owned(),
        _ => String::new(),
    };
    conn.close(0u32.into(), b"thanks");
    match answer {
        Ok(Ok(Frame::Joined { cert_pem, ca_pem, node, by, ca_pq_pem, pq_cert_pem })) => {
            if !token_ca(fp, &ca_pem, &ca_pq_pem) {
                return Err(Invite::Stranger("the CA sent is not the token's".into()));
            }
            Ok(JoinGrant { cert_pem, ca_pem, node, by, ca_pq_pem, pq_cert_pem })
        }
        Ok(Ok(other)) => Err(Invite::Stranger(format!("unexpected answer {other:?}"))),
        Ok(Err(e)) if !why.is_empty() => Err(Invite::Refused(format!("{why} ({e})"))),
        Ok(Err(e)) => Err(Invite::Stranger(e.0)),
        Err(_) => Err(Invite::Stranger("no answer".into())),
    }
}

/// Whether the token's CA fingerprint is one of the CAs a node that joined got (the P-256 one, or
/// the post-quantum one: the one the CA's node shows on its links).
fn token_ca(fp: &str, ca_pem: &str, ca_pq_pem: &str) -> bool {
    crate::pki::fingerprint(ca_pem).ok().as_deref() == Some(fp) || (!ca_pq_pem.is_empty() && crate::pki::fingerprint(ca_pq_pem).ok().as_deref() == Some(fp))
}

/// A certificate as PEM.
fn pem_of(der: &CertificateDer<'_>) -> String {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD.encode(der.as_ref());
    let mut out = String::from("-----BEGIN CERTIFICATE-----\n");
    for line in b64.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(line).unwrap_or_default());
        out.push('\n');
    }
    out.push_str("-----END CERTIFICATE-----\n");
    out
}

/// Takes any certificate whose key signs the handshake, for the invitation only: the dialer of a
/// waiting node (whose certificate is self-signed), and as that node, the dialer's (checked
/// against the token's CA after the handshake, in [`answer_invite`]).
#[derive(Debug)]
struct AnyCert {
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl rustls::client::danger::ServerCertVerifier for AnyCert {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

impl rustls::server::danger::ClientCertVerifier for AnyCert {
    fn root_hint_subjects(&self) -> &[rustls::DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::server::danger::ClientCertVerified, rustls::Error> {
        Ok(rustls::server::danger::ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// Trusts a server whose certificate the cluster CA `ca` signed, whatever
/// node it names: which node it is, its hello says and `names` checks after
/// the handshake, as for nodes that dial in (D-U19).
#[derive(Debug)]
struct ClusterCa {
    cas: Arc<Vec<CertificateDer<'static>>>,
    provider: Arc<rustls::crypto::CryptoProvider>,
}

/// Whether one of the cluster's CAs signed `ee` for `usage`, now (Round 60: the P-256 CA and the
/// post-quantum one while nodes move over).
fn chain_to_any(cas: &[CertificateDer<'static>], ee: &CertificateDer<'_>, provider: &rustls::crypto::CryptoProvider, now: rustls::pki_types::UnixTime, server: bool) -> Result<(), rustls::Error> {
    let mut last = rustls::Error::General("no CA to check against".into());
    for ca in cas {
        let usage = if server { webpki::KeyUsage::server_auth() } else { webpki::KeyUsage::client_auth() };
        match chain_to(ca, ee, provider, now, usage) {
            Ok(()) => return Ok(()),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Whether the CA `ca` signed `ee` for `usage` (a server, a client), now. A post-quantum CA's
/// (SLH-DSA, which webpki does not check): pqpki.rs.
fn chain_to(ca: &CertificateDer<'_>, ee: &CertificateDer<'_>, provider: &rustls::crypto::CryptoProvider, now: rustls::pki_types::UnixTime, usage: webpki::KeyUsage) -> Result<(), rustls::Error> {
    if crate::pqpki::is_pq_ca(ca.as_ref()) {
        return crate::pqpki::verify(ca.as_ref(), ee.as_ref(), now.as_secs())
            .map(|_| ())
            .map_err(|e| rustls::Error::General(format!("not a node of this cluster: {e}")));
    }
    let anchor = webpki::anchor_from_trusted_cert(ca).map_err(|e| rustls::Error::General(format!("the CA: {e}")))?;
    let cert = webpki::EndEntityCert::try_from(ee).map_err(|e| rustls::Error::General(format!("the certificate: {e}")))?;
    cert.verify_for_usage(provider.signature_verification_algorithms.all, &[anchor], &[], now, usage, None, None)
        .map(|_| ())
        .map_err(|e| rustls::Error::General(format!("not a node of this cluster: {e}")))
}

impl rustls::client::danger::ServerCertVerifier for ClusterCa {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        chain_to_any(&self.cas, end_entity, &self.provider, now, true).map(|()| rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// Takes a dialer whose certificate one of the cluster's CAs signed, or one without (a joining
/// node: refused at its hello unless it asks to join).
#[derive(Debug)]
struct ClusterClients {
    cas: Arc<Vec<CertificateDer<'static>>>,
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl rustls::server::danger::ClientCertVerifier for ClusterClients {
    fn offer_client_auth(&self) -> bool {
        true
    }

    fn client_auth_mandatory(&self) -> bool {
        false
    }

    fn root_hint_subjects(&self) -> &[rustls::DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::server::danger::ClientCertVerified, rustls::Error> {
        chain_to_any(&self.cas, end_entity, &self.provider, now, false).map(|()| rustls::server::danger::ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// Trusts a server whose certificate chain holds the CA with this
/// fingerprint, and whose certificate that CA signed (for any node: a
/// joining node does not know the GUIDs, D-U19).
#[derive(Debug)]
struct PinnedCa {
    fingerprint: [u8; 32],
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl rustls::client::danger::ServerCertVerifier for PinnedCa {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        use sha2::{Digest, Sha256};
        let ca = intermediates
            .iter()
            .find(|c| Sha256::digest(c.as_ref()).as_slice() == self.fingerprint)
            .ok_or_else(|| rustls::Error::General("the node's CA is not the token's".into()))?;
        let _ = (server_name, ocsp_response);
        chain_to(ca, end_entity, &self.provider, now, webpki::KeyUsage::server_auth()).map(|()| rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// The certificate the other side presented, which rustls has checked
/// against the cluster CA.
fn live(m: &Mutex<BTreeMap<NodeId, Live>>, peer: &NodeId) -> Option<Connection> {
    let links = m.lock().unwrap_or_else(|e| e.into_inner());
    links.get(peer).filter(|l| l.conn.close_reason().is_none()).map(|l| l.conn.clone())
}

fn peer_cert(conn: &Connection) -> Option<CertificateDer<'static>> {
    let certs = conn.peer_identity()?.downcast::<Vec<CertificateDer<'static>>>().ok()?;
    certs.into_iter().next()
}

/// Whether `cert` names the node `node`.
fn names(cert: &CertificateDer<'_>, node: &str) -> Result<(), LinkError> {
    let ee = webpki::EndEntityCert::try_from(cert).map_err(err)?;
    let name = ServerName::try_from(node).map_err(err)?;
    ee.verify_is_valid_for_subject_name(&name).map_err(err)
}

async fn write_frame(send: &mut SendStream, frame: &Frame) -> Result<(), LinkError> {
    let body = serde_json::to_vec(frame).map_err(err)?;
    let mut buf = Vec::with_capacity(4 + body.len());
    buf.extend_from_slice(&(body.len() as u32).to_be_bytes());
    buf.extend_from_slice(&body);
    send.write_all(&buf).await.map_err(err)
}

async fn read_frame(recv: &mut RecvStream) -> Result<Frame, LinkError> {
    read_frame_of(recv, MAX_FRAME).await
}

async fn read_frame_of(recv: &mut RecvStream, most: usize) -> Result<Frame, LinkError> {
    let mut len = [0u8; 4];
    recv.read_exact(&mut len).await.map_err(err)?;
    let len = u32::from_be_bytes(len) as usize;
    if len > most {
        return Err(LinkError(format!("a frame of {len} bytes")));
    }
    let mut body = vec![0u8; len];
    recv.read_exact(&mut body).await.map_err(err)?;
    serde_json::from_slice(&body).map_err(err)
}

/// The UDP buffers a link's socket asks for (Round 29): with the default (208 KiB on Linux) the
/// kernel dropped packets of fast transfers (UdpRcvbufErrors), and a routed link carried a third
/// of what it could. The kernel caps them at net.core.rmem_max / wmem_max: osada-setup raises
/// those (/etc/sysctl.d/60-osada.conf).
pub const UDP_BUFFER: usize = 8 << 20;

/// A UDP socket bound to `addr` with [`UDP_BUFFER`] asked for; says so when the kernel gives less.
fn udp_socket(addr: SocketAddr) -> std::io::Result<std::net::UdpSocket> {
    let socket = std::net::UdpSocket::bind(addr)?;
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        let fd = socket.as_raw_fd();
        let mut got = Vec::new();
        for opt in [libc::SO_RCVBUF, libc::SO_SNDBUF] {
            let want = UDP_BUFFER as libc::c_int;
            // SAFETY: setsockopt/getsockopt on a socket this function owns, with an int of the right size
            unsafe {
                libc::setsockopt(fd, libc::SOL_SOCKET, opt, &want as *const _ as *const libc::c_void, std::mem::size_of::<libc::c_int>() as libc::socklen_t);
                let mut have: libc::c_int = 0;
                let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
                libc::getsockopt(fd, libc::SOL_SOCKET, opt, &mut have as *mut _ as *mut libc::c_void, &mut len);
                got.push(have as usize);
            }
        }
        // Linux reports twice what it keeps for its own bookkeeping
        if got.iter().any(|g| *g < UDP_BUFFER) {
            eprintln!(
                "link: the UDP buffers of {addr} are {} KiB to receive and {} KiB to send (asked {} KiB): fast transfers lose packets; raise net.core.rmem_max and net.core.wmem_max to {UDP_BUFFER} (osada-setup writes /etc/sysctl.d/60-osada.conf)",
                got[0] / 1024, got[1] / 1024, UDP_BUFFER / 1024
            );
        }
    }
    Ok(socket)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pki::{Ca, NodeCert, P256PublicKey};

    fn n(s: &str) -> NodeId {
        NodeId(s.into())
    }

    fn local() -> SocketAddr {
        "127.0.0.1:0".parse().unwrap()
    }

    fn node(ca: &Ca, name: &str) -> Arc<Link> {
        let link = Link::bind(&ca.issue(name).unwrap().tls().unwrap(), local()).unwrap();
        link.spawn_accept();
        link
    }

    async fn until(what: &str, f: impl Fn() -> bool) {
        for _ in 0..200 {
            if f() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("timed out waiting for {what}");
    }

    async fn until_long(what: &str, f: impl Fn() -> bool) {
        for _ in 0..600 {
            if f() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("timed out waiting for {what}");
    }

    /// Round 26: a branch node reaches a node it has no link to through its gateway; the
    /// connection is end to end (the hellos and certificates of the two), streams and calls work.
    #[tokio::test]
    async fn a_node_reached_through_another() {
        let ca = Ca::new().unwrap();
        let (a, b, c) = (node(&ca, "branch"), node(&ca, "gateway"), node(&ca, "public"));
        a.dial(&n("gateway"), b.local_addr().unwrap()).await.unwrap();
        b.dial(&n("public"), c.local_addr().unwrap()).await.unwrap();
        until_long("a path from branch to public", || a.router.next_hop(&n("public")) == Some(n("gateway"))).await;
        until_long("a path back", || c.router.next_hop(&n("branch")) == Some(n("gateway"))).await;
        a.dial_routed(&n("public")).await.unwrap();
        assert!(a.direct_peers() == [n("gateway")], "{:?}", a.direct_peers());
        until("public to see the routed link", || c.peers().contains(&n("branch"))).await;
        a.ping(&n("public")).await.unwrap();
        c.ping(&n("branch")).await.unwrap();
        c.take_calls(Arc::new(|from: &NodeId, body: serde_json::Value| serde_json::json!({ "from": from.0, "got": body })));
        let r = a.call(&n("public"), serde_json::json!("hi")).await.unwrap();
        assert_eq!(r, serde_json::json!({ "from": "branch", "got": "hi" }));
        // a megabyte on a stream, both ways
        c.take_streams(Arc::new(|_from, _kind, _head, mut send: SendStream, mut recv: RecvStream| Box::pin(async move {
            let got = recv.read_to_end(4 << 20).await.unwrap();
            write_head(&mut send, serde_json::json!({ "len": got.len() })).await.unwrap();
            send.write_all(&got).await.unwrap();
            send.finish().unwrap();
        })));
        let (mut send, mut recv) = a.open_stream(&n("public"), "echo", serde_json::json!({})).await.unwrap();
        let big: Vec<u8> = (0..1_000_000u32).map(|i| (i % 251) as u8).collect();
        send.write_all(&big).await.unwrap();
        send.finish().unwrap();
        assert_eq!(read_head(&mut recv).await.unwrap(), serde_json::json!({ "len": 1_000_000 }));
        assert_eq!(recv.read_to_end(4 << 20).await.unwrap(), big);
        assert!(b.router.counts().0 > 100, "the gateway passed packets on: {:?}", b.router.counts());
    }

    /// Round 26's end: the rest through gw1, bulk through gw2 (node control's bulk uplinks); a bulk
    /// stream goes on a link of its own whose packets gw2 carries, a call on the other through gw1.
    #[tokio::test]
    async fn bulk_takes_its_own_way() {
        let ca = Ca::new().unwrap();
        let (a, g1, g2, c) = (node(&ca, "branch"), node(&ca, "gw1"), node(&ca, "gw2"), node(&ca, "public"));
        for g in [&g1, &g2] {
            a.dial(g.me(), g.local_addr().unwrap()).await.unwrap();
            g.dial(&n("public"), c.local_addr().unwrap()).await.unwrap();
        }
        let mut p = crate::overlay::Policy::default();
        p.set(&n("branch"), &n("gw2"), Some(100.0));
        p.set_bulk(&n("branch"), &n("gw1"), Some(100.0));
        p.set_bulk(&n("branch"), &n("gw2"), Some(1.0));
        for x in [&a, &g1, &g2, &c] {
            x.router.set_policy(p.clone());
        }
        until_long("the rest through gw1", || a.router.next_hop(&n("public")) == Some(n("gw1"))).await;
        until_long("bulk through gw2", || a.router.next_hop_class(&n("public"), crate::overlay::BULK) == Some(n("gw2"))).await;
        until_long("and back", || c.router.next_hop_class(&n("branch"), crate::overlay::BULK) == Some(n("gw2"))).await;
        assert!(a.router.bulk_differs(&n("public")));
        a.dial_routed(&n("public")).await.unwrap();
        c.take_streams(Arc::new(|_from, _kind, _head, mut send: SendStream, mut recv: RecvStream| Box::pin(async move {
            let got = recv.read_to_end(8 << 20).await.unwrap();
            write_head(&mut send, serde_json::json!({ "len": got.len() })).await.unwrap();
            send.finish().unwrap();
        })));
        // the first bulk stream dials bulk's own link
        let _ = a.open_stream(&n("public"), "piece", serde_json::json!({})).await;
        until("a bulk link", || a.routed_bulk_peers().len() == 1).await;
        let (f1, f2) = (g1.router.counts().0, g2.router.counts().0);
        let big: Vec<u8> = (0..2_000_000u32).map(|i| (i % 251) as u8).collect();
        let (mut send, mut recv) = a.open_stream(&n("public"), "piece", serde_json::json!({})).await.unwrap();
        send.write_all(&big).await.unwrap();
        send.finish().unwrap();
        assert_eq!(read_head(&mut recv).await.unwrap(), serde_json::json!({ "len": 2_000_000 }));
        let (d1, d2) = (g1.router.counts().0 - f1, g2.router.counts().0 - f2);
        assert!(d2 > 1000 && d1 < 200, "bulk's packets through gw2 ({d2}), not gw1 ({d1})");
        // the rest still through gw1
        let f1 = g1.router.counts().0;
        for _ in 0..20 {
            a.ping(&n("public")).await.unwrap();
        }
        assert!(g1.router.counts().0 - f1 >= 20, "pings through gw1");
    }

    /// Round 26: two gateways; node control says which one first; when it goes, the other carries
    /// the same connection on.
    #[tokio::test]
    async fn a_gateway_fails_over() {
        let ca = Ca::new().unwrap();
        let (a, g1, g2, c) = (node(&ca, "branch"), node(&ca, "gw1"), node(&ca, "gw2"), node(&ca, "public"));
        for g in [&g1, &g2] {
            a.dial(g.me(), g.local_addr().unwrap()).await.unwrap();
            g.dial(&n("public"), c.local_addr().unwrap()).await.unwrap();
        }
        // gw2 is the failover (an uplink second: ×100) on every node, as node control gives it
        let mut p = crate::overlay::Policy::default();
        p.set(&n("branch"), &n("gw2"), Some(100.0));
        for x in [&a, &g1, &g2, &c] {
            x.router.set_policy(p.clone());
        }
        until_long("branch to go through gw1", || a.router.next_hop(&n("public")) == Some(n("gw1"))).await;
        until_long("public to come back through gw1", || c.router.next_hop(&n("branch")) == Some(n("gw1"))).await;
        a.dial_routed(&n("public")).await.unwrap();
        a.ping(&n("public")).await.unwrap();
        // gw1 goes away
        g1.close_and_wait().await;
        until_long("branch to go through gw2", || a.router.next_hop(&n("public")) == Some(n("gw2"))).await;
        until_long("public to come back through gw2", || c.router.next_hop(&n("branch")) == Some(n("gw2"))).await;
        let mut ok = false;
        for _ in 0..40 {
            if tokio::time::timeout(Duration::from_secs(2), a.ping(&n("public"))).await.is_ok_and(|r| r.is_ok()) {
                ok = true;
                break;
            }
        }
        assert!(ok, "the routed link carried on through gw2");
        assert_eq!(a.routed_peers().len(), 1, "the same routed link, not a new one");
    }

    /// home dials edge; edge, which dialed nobody, reaches home over the
    /// same connection.
    #[tokio::test]
    async fn either_side_uses_the_link() {
        let ca = Ca::new().unwrap();
        let (home, edge) = (node(&ca, "home"), node(&ca, "edge"));
        home.dial(&n("edge"), edge.local_addr().unwrap()).await.unwrap();
        until("edge to see the link", || edge.peers() == [n("home")]).await;
        edge.ping(&n("home")).await.unwrap();
        home.ping(&n("edge")).await.unwrap();
        // Dialing again while the link is up changes nothing.
        home.dial(&n("edge"), edge.local_addr().unwrap()).await.unwrap();
        assert_eq!((home.peers(), edge.peers()), (vec![n("edge")], vec![n("home")]));
    }

    #[tokio::test]
    async fn strangers_are_refused() {
        let ca = Ca::new().unwrap();
        let edge = node(&ca, "edge");
        let addr = edge.local_addr().unwrap();

        // Another cluster's node: its certificate is not from our CA.
        let stranger = node(&Ca::new().unwrap(), "home");
        assert!(stranger.dial(&n("edge"), addr).await.is_err());

        // The right cluster, the wrong name: edge's certificate does not
        // name "mail".
        let home = node(&ca, "home");
        assert!(home.dial(&n("mail"), addr).await.is_err());

        // A node of the cluster saying it is another one.
        let mut liar = ca.issue("eve").unwrap().tls().unwrap();
        liar.node = "home".into();
        let liar = Link::bind(&liar, local()).unwrap();
        assert!(liar.dial(&n("edge"), addr).await.is_err());

        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(edge.peers().is_empty());
        home.dial(&n("edge"), addr).await.unwrap();
        home.ping(&n("edge")).await.unwrap();
    }

    #[tokio::test]
    async fn both_dialing_at_once_leaves_one_link() {
        let ca = Ca::new().unwrap();
        let (a, b) = (node(&ca, "home"), node(&ca, "edge"));
        let (to_b, to_a) = (n("edge"), n("home"));
        let (ra, rb) = tokio::join!(a.dial(&to_b, b.local_addr().unwrap()), b.dial(&to_a, a.local_addr().unwrap()));
        // One of the two may lose its dial to the other's; never both.
        assert!(ra.is_ok() || rb.is_ok(), "{ra:?} {rb:?}");
        until("one link each way", || a.peers() == [n("edge")] && b.peers() == [n("home")]).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        a.ping(&n("edge")).await.unwrap();
        b.ping(&n("home")).await.unwrap();
    }

    /// D-U19: a node dialed by its address alone; its hello and certificate say which it is.
    #[tokio::test]
    async fn any_node_of_the_cluster_at_an_address() {
        let ca = Ca::new().unwrap();
        let id = crate::placement::NodeId::fresh();
        let a = node(&ca, &id.0);
        let addr = a.local_addr().unwrap();
        let b = node(&ca, "b");
        assert_eq!(b.dial_any(addr).await.unwrap(), id);
        b.ping(&id).await.unwrap();
        until("a to see b", || a.peers() == [n("b")]).await;
        // the address, but another node expected there
        let c = node(&ca, "c");
        assert!(c.dial(&n("someone-else"), addr).await.unwrap_err().0.contains("answered"));
        // a node of another cluster is not taken, either way
        let stranger = node(&Ca::new().unwrap(), "s");
        assert!(stranger.dial_any(addr).await.is_err());
        assert!(c.dial_any(stranger.local_addr().unwrap()).await.is_err());
        // keep dialing an address: one link, its id learned
        let d = node(&ca, "d");
        d.spawn_keep_dialing_at(None, addr);
        until("d linked to a", || d.peers() == [id.clone()]).await;
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert_eq!(d.peers(), [id.clone()]);
    }

    #[tokio::test]
    async fn a_node_joins_with_a_token() {
        let ca = Arc::new(Ca::new().unwrap());
        let home = node(&ca, "home");
        let issuer = ca.clone();
        home.take_joins(Arc::new(move |req: JoinRequest| {
            if req.token != "s3cret" {
                return Err("unknown or used token".into());
            }
            let key = P256PublicKey::from_hex(&req.public_key).map_err(|e| e.to_string())?;
            let cert_pem = issuer.issue_for(&req.node, &key).map_err(|e| e.to_string())?;
            Ok(JoinGrant { cert_pem, ca_pem: issuer.cert_pem.clone(), node: req.node.clone(), by: String::new(), ca_pq_pem: String::new(), pq_cert_pem: String::new() })
        }));
        let addr = home.local_addr().unwrap();
        let fp = ca.fingerprint().unwrap();
        let key = rcgen::KeyPair::generate().unwrap();
        let req = |token: &str| JoinRequest { node: "edge".into(), token: token.into(), public_key: hex::encode(key.public_key_raw()), ml_dsa_public: String::new(), mce_sha256: String::new() };

        let e = request_join(addr, &fp, req("guess")).await.unwrap_err();
        assert!(e.0.contains("unknown or used token"), "{e}");
        // A node that is not of the token's cluster is not trusted.
        let other = Ca::new().unwrap().fingerprint().unwrap();
        assert!(request_join(addr, &other, req("s3cret")).await.is_err());

        // The right token: a certificate for the key the new node kept, and
        // with it a link.
        let grant = request_join(addr, &fp, req("s3cret")).await.unwrap();
        assert_eq!(grant.by, "home");
        let cert = NodeCert { node: grant.node, cert_pem: grant.cert_pem, key_pem: key.serialize_pem(), ca_pem: grant.ca_pem };
        let edge = Link::bind(&cert.tls().unwrap(), local()).unwrap();
        edge.spawn_accept();
        edge.dial(&n("home"), addr).await.unwrap();
        edge.ping(&n("home")).await.unwrap();
        until("home to see edge", || home.peers() == [n("edge")]).await;
        home.ping(&n("edge")).await.unwrap();
    }

    /// A node that reaches only a node of the cluster without the CA (a private network behind
    /// it) joins through it: the join goes on to the CA's node and the answer comes back.
    #[tokio::test]
    async fn a_join_passed_on_by_another_node() {
        let ca = Arc::new(Ca::new().unwrap());
        let home = node(&ca, "home");
        let gw = node(&ca, "gw");
        let issuer = ca.clone();
        home.take_joins(Arc::new(move |req: JoinRequest| {
            if req.token != "s3cret" {
                return Err("unknown or used token".into());
            }
            let key = P256PublicKey::from_hex(&req.public_key).map_err(|e| e.to_string())?;
            let cert_pem = issuer.issue_for(&req.node, &key).map_err(|e| e.to_string())?;
            Ok(JoinGrant { cert_pem, ca_pem: issuer.cert_pem.clone(), node: req.node.clone(), by: String::new(), ca_pq_pem: String::new(), pq_cert_pem: String::new() })
        }));
        let fp = ca.fingerprint().unwrap();
        let key = rcgen::KeyPair::generate().unwrap();
        let req = |token: &str| JoinRequest { node: "branch".into(), token: token.into(), public_key: hex::encode(key.public_key_raw()), ml_dsa_public: String::new(), mce_sha256: String::new() };
        // gw has no link yet: nobody to pass it on to
        let e = request_join(gw.local_addr().unwrap(), &fp, req("s3cret")).await.unwrap_err();
        assert!(e.0.contains("no node it has a link to"), "{e}");
        gw.dial(&n("home"), home.local_addr().unwrap()).await.unwrap();
        let e = request_join(gw.local_addr().unwrap(), &fp, req("guess")).await.unwrap_err();
        assert!(e.0.contains("unknown or used token"), "{e}");
        let grant = request_join(gw.local_addr().unwrap(), &fp, req("s3cret")).await.unwrap();
        assert_eq!(grant.by, "home");
        assert_eq!(grant.node, "branch");
        // with it a link to gw, the only node it reaches
        let cert = NodeCert { node: grant.node, cert_pem: grant.cert_pem, key_pem: key.serialize_pem(), ca_pem: grant.ca_pem };
        let branch = Link::bind(&cert.tls().unwrap(), local()).unwrap();
        branch.spawn_accept();
        branch.dial(&n("gw"), gw.local_addr().unwrap()).await.unwrap();
        branch.ping(&n("gw")).await.unwrap();
    }

    /// The join the other way round: the new node waits, the CA's node dials it.
    #[tokio::test]
    async fn a_waiting_node_is_invited() {
        let ca = Arc::new(Ca::new().unwrap());
        let home = node(&ca, "home");
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let (issuer, s) = (ca.clone(), seen.clone());
        home.take_joins(Arc::new(move |req: JoinRequest| {
            s.lock().unwrap().push(req.token.clone());
            if req.token != "s3cret" {
                return Err("unknown or used token".into());
            }
            let key = P256PublicKey::from_hex(&req.public_key).map_err(|e| e.to_string())?;
            let cert_pem = issuer.issue_for(&req.node, &key).map_err(|e| e.to_string())?;
            Ok(JoinGrant { cert_pem, ca_pem: issuer.cert_pem.clone(), node: req.node.clone(), by: String::new(), ca_pq_pem: String::new(), pq_cert_pem: String::new() })
        }));
        // another cluster's CA node, which takes joins as well
        let other_ca = Arc::new(Ca::new().unwrap());
        let other = node(&other_ca, "stranger");
        let (oi, os) = (other_ca.clone(), seen.clone());
        other.take_joins(Arc::new(move |req: JoinRequest| {
            os.lock().unwrap().push(format!("stranger got {}", req.token));
            let key = P256PublicKey::from_hex(&req.public_key).map_err(|e| e.to_string())?;
            Ok(JoinGrant { cert_pem: oi.issue_for(&req.node, &key).map_err(|e| e.to_string())?, ca_pem: oi.cert_pem.clone(), node: req.node.clone(), by: String::new(), ca_pq_pem: String::new(), pq_cert_pem: String::new() })
        }));
        let fp = ca.fingerprint().unwrap();
        let key = rcgen::KeyPair::generate().unwrap();
        let req = |token: &str| JoinRequest { node: "edge".into(), token: token.into(), public_key: hex::encode(key.public_key_raw()), ml_dsa_public: String::new(), mce_sha256: String::new() };
        let free = || {
            let s = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
            s.local_addr().unwrap()
        };

        // a node of another cluster is refused before the token is said; the wait goes on, and a
        // refusal by the token's cluster ends it
        let at = free();
        let waiting = tokio::spawn({
            let (fp, r) = (fp.clone(), req("guess"));
            async move { wait_join(at, &fp, r).await }
        });
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(other.invite(at).await.is_err());
        let e = home.invite(at).await.unwrap_err();
        assert!(e.0.contains("unknown or used token"), "{e}");
        let e = waiting.await.unwrap().unwrap_err();
        assert!(e.0.contains("refused by the cluster") && e.0.contains("unknown or used token"), "{e}");
        assert_eq!(*seen.lock().unwrap(), ["guess"], "the stranger never heard a token");

        // the right token: a certificate, and with it a link either way
        let at = free();
        let waiting = tokio::spawn({
            let (fp, r) = (fp.clone(), req("s3cret"));
            async move { wait_join(at, &fp, r).await }
        });
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(home.invite(at).await.unwrap(), "edge");
        let grant = waiting.await.unwrap().unwrap();
        assert_eq!(grant.by, "home");
        let cert = NodeCert { node: grant.node, cert_pem: grant.cert_pem, key_pem: key.serialize_pem(), ca_pem: grant.ca_pem };
        let edge = Link::bind(&cert.tls().unwrap(), at).unwrap();
        edge.spawn_accept();
        home.dial(&n("edge"), at).await.unwrap();
        edge.ping(&n("home")).await.unwrap();
        home.ping(&n("edge")).await.unwrap();
    }

    /// Round 60: two nodes with post-quantum certificates (SLH-DSA CA, ML-DSA-87) and McEliece keys:
    /// the first link fetches the other's McEliece key, checks it, and dials again with it; calls
    /// work; a node that trusts the P-256 CA alone takes neither.
    #[tokio::test]
    async fn post_quantum_links() {
        use crate::pqpki::{NodeKeys, PqCa, cert_der};
        let ca = Ca::new().unwrap();
        let pq = PqCa::new().unwrap();
        let pq_der = CertificateDer::from(cert_der(&pq.cert_pem).unwrap());
        let dirs: Vec<_> = (0..2).map(|i| crate::testutil::TempDir::new(&format!("pqlink{i}"))).collect();
        let mk = |name: &str, dir: &std::path::Path| {
            let keys = NodeKeys::generate().unwrap();
            let mut t = ca.issue(name).unwrap().tls().unwrap();
            t.ca_pq = Some(pq_der.clone());
            t.pq = Some(crate::pki::PqIdentity {
                cert: CertificateDer::from(cert_der(&pq.issue(name, &keys.ml_dsa_public, &keys.mce_sha256()).unwrap()).unwrap()),
                key: rustls::pki_types::PrivateKeyDer::Pkcs8(keys.ml_dsa_pkcs8.clone().into()),
            });
            t.mce = crate::pqkx::OwnKey::new(&keys.mce_public, &keys.mce_secret);
            t.mce_public = Some(Arc::new(keys.mce_public.clone()));
            t.dir = Some(dir.to_path_buf());
            t
        };
        let a = Link::bind(&mk("pa", dirs[0].path()), local()).unwrap();
        a.spawn_accept();
        let b = Link::bind(&mk("pb", dirs[1].path()), local()).unwrap();
        b.spawn_accept();
        a.take_calls(Arc::new(|_, v| v));
        b.dial(&n("pa"), a.local_addr().unwrap()).await.unwrap();
        until_long("b dials a again with McEliece", || b.mce_links() >= 1).await;
        assert!(dirs[1].path().join("tls/peers/pa.mce").exists());
        until("the link", || b.connection(&n("pa")).is_some()).await;
        let r = b.call(&n("pa"), serde_json::json!({ "x": 1 })).await.unwrap();
        assert_eq!(r, serde_json::json!({ "x": 1 }));
        // a node that trusts the P-256 CA alone: a's certificate is not from it
        let old = Link::bind(&ca.issue("pc").unwrap().tls().unwrap(), local()).unwrap();
        old.spawn_accept();
        assert!(old.dial(&n("pa"), a.local_addr().unwrap()).await.is_err());
        // a node with a P-256 certificate that trusts both: a takes it, it takes a
        let mut mixed = ca.issue("pd").unwrap().tls().unwrap();
        mixed.ca_pq = Some(pq_der.clone());
        let mixed = Link::bind(&mixed, local()).unwrap();
        mixed.spawn_accept();
        mixed.dial(&n("pa"), a.local_addr().unwrap()).await.unwrap();
        assert!(mixed.ping(&n("pa")).await.is_ok());
    }

}
