//! Routes through nodes (Round 26, D-R1). A node reaches any node of the cluster through others,
//! not only those it has a direct link to: branch offices whose nodes see one gateway, that gateway
//! seeing the public nodes, as deep as it goes; two nodes behind NAT through an edge both reach.
//!
//! - **Who is linked to whom.** Every node announces its live direct links (an [`Lsa`]: its id, a
//!   sequence, each neighbour with the link's round trip) to its neighbours every 5 s and when one
//!   comes or goes; each passes on what is new to it, so every node knows the whole graph. An
//!   announcement not renewed for 30 s is dropped.
//! - **Which way.** Every node computes the cheapest path to every other (Dijkstra): a link costs its
//!   round trip plus a hop, times what node control says of it ([`Policy`]: a node's uplinks in their
//!   order, a link preferred, a backup only, off). Only the next hop is kept.
//! - **The packets.** A second QUIC endpoint on each node runs on a virtual socket ([`VirtSocket`]):
//!   what it sends to a node goes, with a small header (to, from, hops left), to the next hop, in a
//!   QUIC datagram of the direct link (or on a stream of that link while a datagram cannot carry it);
//!   a node passes on what is not its own, and gives its own to its endpoint. A connection over it is
//!   an ordinary link (crate::link): the same certificates and hello, end to end, so a node in between
//!   carries packets it can neither read nor forge. A loss on the way (a full queue, a path that
//!   changed) is QUIC's to repair; a path that fails is replaced within seconds without the connection
//!   over it noticing more than a pause.
//! - **Kinds of traffic** (Round 26's end). Every path is worked out twice: for the rest, and for
//!   bulk (piece stores, backups, copies of sites, edge copies, big files), each with node control's
//!   costs for it (a node's bulk uplinks, a link's use for bulk). A packet says which (its class);
//!   each hop forwards it by that class's next hop. A routed connection of the bulk class has the
//!   virtual port 7442; it is made only when bulk's path differs from the rest's.

use std::{
    cmp::Ordering as CmpOrdering,
    collections::{BTreeMap, BinaryHeap, HashMap, VecDeque},
    fmt, io,
    net::{Ipv6Addr, SocketAddr, SocketAddrV6},
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll, Waker},
    time::{Duration, Instant},
};

use bytes::Bytes;
use quinn::{
    AsyncUdpSocket, Connection, RecvStream, UdpPoller,
    udp::{RecvMeta, Transmit},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::placement::NodeId;

/// The port of every virtual address (any would do: the address names a node); the bulk class's
/// connections have the next one.
const PORT: u16 = 7441;
/// version, hops left, class, to, from
const HEADER: usize = 19;
const VERSION: u8 = 2;
/// The classes of traffic: the rest, and bulk.
pub const CLASSES: usize = 2;
pub const REST: u8 = 0;
pub const BULK: u8 = 1;
/// The most hops a packet takes.
pub const TTL: u8 = 16;
const ANNOUNCE: Duration = Duration::from_secs(5);
const AGE: Duration = Duration::from_secs(30);
/// Packets waiting for this node's endpoint, and on a stream to a next hop; more are dropped.
const QUEUE: usize = 4096;
/// What a hop costs beside its round trip (ms): of two paths alike, the one with fewer hops.
const HOP: f64 = 1.0;
/// The factor of a link turned off that is the only one of a node (Round 29): above any failover.
const LAST_RESORT: f64 = 1e8;

/// A node's id as the packets carry it: the first 8 bytes of its id's SHA-256.
pub type Hash = [u8; 8];

pub fn hash(id: &NodeId) -> Hash {
    let d = Sha256::digest(id.0.as_bytes());
    d[..8].try_into().expect("8 bytes")
}

/// The virtual address of a node on the routed endpoint: fd05:<hash>::, a private IPv6 range.
pub fn addr_of(h: Hash) -> SocketAddr {
    addr_of_class(h, REST)
}

/// The virtual address of a node for a class of traffic (its port: 7441 + the class).
pub fn addr_of_class(h: Hash, class: u8) -> SocketAddr {
    let mut ip = [0u8; 16];
    ip[0] = 0xfd;
    ip[1] = 0x05;
    ip[2..10].copy_from_slice(&h);
    SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::from(ip), PORT + (class.min(CLASSES as u8 - 1)) as u16, 0, 0))
}

/// The class of traffic of a virtual address (a routed connection's remote address).
pub fn class_of(a: &SocketAddr) -> u8 {
    match a.port().checked_sub(PORT) {
        Some(c) if (c as usize) < CLASSES => c as u8,
        _ => REST,
    }
}

fn hash_of(a: &SocketAddr) -> Option<Hash> {
    match a {
        SocketAddr::V6(v) if v.ip().octets()[..2] == [0xfd, 0x05] => v.ip().octets()[2..10].try_into().ok(),
        _ => None,
    }
}

/// One node's live direct links, as it announces them: each neighbour with the round trip (µs).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lsa {
    pub origin: String,
    pub seq: u64,
    pub peers: Vec<(String, u32)>,
}

/// What node control says of the links (crate::placement::Placement::route_policy): a factor on a
/// pair's cost (1 when not said), or `None`: never used; `bulk`, for bulk traffic, where it differs
/// (a pair not there: as `factor`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Policy {
    pub factor: BTreeMap<(NodeId, NodeId), Option<f64>>,
    pub bulk: BTreeMap<(NodeId, NodeId), Option<f64>>,
}

impl Policy {
    pub fn key(a: &NodeId, b: &NodeId) -> (NodeId, NodeId) {
        if a <= b { (a.clone(), b.clone()) } else { (b.clone(), a.clone()) }
    }

    /// The factor of the link between `a` and `b`; `None`: off.
    pub fn of(&self, a: &NodeId, b: &NodeId) -> Option<f64> {
        match self.factor.get(&Self::key(a, b)) {
            None => Some(1.0),
            Some(x) => *x,
        }
    }

    /// The factor of the link for a class of traffic.
    pub fn of_class(&self, class: u8, a: &NodeId, b: &NodeId) -> Option<f64> {
        if class == BULK {
            if let Some(x) = self.bulk.get(&Self::key(a, b)) {
                return *x;
            }
        }
        self.of(a, b)
    }

    /// Sets the factor of a pair (the larger of two settings wins; off wins over all).
    pub fn set(&mut self, a: &NodeId, b: &NodeId, f: Option<f64>) {
        Self::set_in(&mut self.factor, a, b, f)
    }

    /// The same, for bulk traffic.
    pub fn set_bulk(&mut self, a: &NodeId, b: &NodeId, f: Option<f64>) {
        Self::set_in(&mut self.bulk, a, b, f)
    }

    fn set_in(m: &mut BTreeMap<(NodeId, NodeId), Option<f64>>, a: &NodeId, b: &NodeId, f: Option<f64>) {
        let k = Self::key(a, b);
        let v = match (m.get(&k), f) {
            (Some(None), _) | (_, None) => None,
            (Some(Some(old)), Some(new)) => Some(old.max(new)),
            (None, Some(new)) => Some(new),
        };
        m.insert(k, v);
    }
}

/// A path as this node sees it: the nodes after this one, and what it costs.
#[derive(Clone, Debug, Serialize)]
pub struct Path {
    pub to: NodeId,
    pub hops: Vec<NodeId>,
    pub cost: f64,
}

pub struct Router {
    me: NodeId,
    me_hash: Hash,
    state: Mutex<State>,
    inbox: Mutex<Inbox>,
}

#[derive(Default)]
struct State {
    /// The live direct links.
    neighbors: BTreeMap<NodeId, Connection>,
    /// A stream per next hop, for packets a datagram cannot carry.
    tunnels: HashMap<NodeId, tokio::sync::mpsc::Sender<Bytes>>,
    lsas: HashMap<NodeId, (Lsa, Instant)>,
    /// The last announcement of a node that is gone (aged out), with when it came (Round 29): whom it
    /// linked to, so the admin pages can say why it is away (its only way was through a node down).
    gone: HashMap<NodeId, (Vec<String>, Instant)>,
    policy: Policy,
    /// per class of traffic
    next: [HashMap<Hash, NodeId>; CLASSES],
    paths: [BTreeMap<NodeId, Path>; CLASSES],
    names: HashMap<Hash, NodeId>,
    seq: u64,
    /// packets passed on and dropped (no route, hops out, a full queue)
    forwarded: u64,
    dropped: u64,
}

#[derive(Default)]
struct Inbox {
    q: VecDeque<(Hash, u8, Bytes)>,
    waker: Option<Waker>,
}

impl fmt::Debug for Router {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Router({})", self.me)
    }
}

/// A frame as crate::link writes it: 4 bytes of length, then JSON.
fn frame(v: &serde_json::Value) -> Vec<u8> {
    let body = serde_json::to_vec(v).unwrap_or_default();
    let mut buf = Vec::with_capacity(4 + body.len());
    buf.extend_from_slice(&(body.len() as u32).to_be_bytes());
    buf.extend_from_slice(&body);
    buf
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

#[derive(PartialEq)]
struct Item(f64, NodeId);
impl Eq for Item {}
impl PartialOrd for Item {
    fn partial_cmp(&self, o: &Self) -> Option<CmpOrdering> {
        Some(self.cmp(o))
    }
}
impl Ord for Item {
    // the cheapest first out of the (max-)heap
    fn cmp(&self, o: &Self) -> CmpOrdering {
        o.0.partial_cmp(&self.0).unwrap_or(CmpOrdering::Equal).then_with(|| o.1.cmp(&self.1))
    }
}

impl Router {
    pub fn new(me: NodeId) -> Arc<Router> {
        let me_hash = hash(&me);
        let mut st = State::default();
        st.names.insert(me_hash, me.clone());
        Arc::new(Router { me, me_hash, state: Mutex::new(st), inbox: Mutex::new(Inbox::default()) })
    }

    fn st(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A direct link came up.
    pub fn neighbor_up(self: &Arc<Self>, peer: &NodeId, conn: Connection) {
        {
            let mut st = self.st();
            st.names.insert(hash(peer), peer.clone());
            st.tunnels.remove(peer);
            st.neighbors.insert(peer.clone(), conn);
            self.recompute(&mut st);
        }
        self.announce();
    }

    /// A direct link went (`id`: its connection's, so a newer one to the same node stays).
    pub fn neighbor_down(self: &Arc<Self>, peer: &NodeId, id: usize) {
        {
            let mut st = self.st();
            if st.neighbors.get(peer).is_none_or(|c| c.stable_id() != id) {
                return;
            }
            st.neighbors.remove(peer);
            st.tunnels.remove(peer);
            self.recompute(&mut st);
        }
        self.announce();
    }

    /// What node control says of the links.
    pub fn set_policy(&self, p: Policy) {
        let mut st = self.st();
        if st.policy != p {
            st.policy = p;
            self.recompute(&mut st);
        }
    }

    /// Nodes whose packets may come before their announcement does.
    pub fn know<'a>(&self, ids: impl IntoIterator<Item = &'a NodeId>) {
        let mut st = self.st();
        for id in ids {
            st.names.insert(hash(id), id.clone());
        }
    }

    /// The next hop towards `to`, if there is a path.
    pub fn next_hop(&self, to: &NodeId) -> Option<NodeId> {
        self.next_hop_class(to, REST)
    }

    /// The next hop towards `to` for a class of traffic.
    pub fn next_hop_class(&self, to: &NodeId, class: u8) -> Option<NodeId> {
        self.st().next[class as usize % CLASSES].get(&hash(to)).cloned()
    }

    /// Every path this node knows.
    pub fn paths(&self) -> Vec<Path> {
        self.paths_class(REST)
    }

    /// Every path for a class of traffic.
    pub fn paths_class(&self, class: u8) -> Vec<Path> {
        self.st().paths[class as usize % CLASSES].values().cloned().collect()
    }

    /// Whether bulk traffic to `to` takes another way than the rest.
    pub fn bulk_differs(&self, to: &NodeId) -> bool {
        let st = self.st();
        st.paths[BULK as usize].get(to).map(|p| &p.hops) != st.paths[REST as usize].get(to).map(|p| &p.hops)
    }

    /// The graph as the announcements say: each node's neighbours with their round trips (ms).
    pub fn graph(&self) -> BTreeMap<String, BTreeMap<String, f64>> {
        let st = self.st();
        let mut g = BTreeMap::new();
        let mine: BTreeMap<String, f64> = st.neighbors.iter().map(|(p, c)| (p.0.clone(), c.rtt().as_secs_f64() * 1e3)).collect();
        g.insert(self.me.0.clone(), mine);
        for (o, (l, _)) in &st.lsas {
            g.insert(o.0.clone(), l.peers.iter().map(|(p, us)| (p.clone(), *us as f64 / 1e3)).collect());
        }
        g
    }

    /// A node no longer announced: whom it linked to when it last was, and how long ago that is.
    pub fn last_links(&self, id: &NodeId) -> Option<(Vec<String>, Duration)> {
        let st = self.st();
        if st.lsas.contains_key(id) {
            return None;
        }
        st.gone.get(id).map(|(p, at)| (p.clone(), at.elapsed()))
    }

    /// Packets passed on and dropped since the start.
    pub fn counts(&self) -> (u64, u64) {
        let st = self.st();
        (st.forwarded, st.dropped)
    }

    fn recompute(&self, st: &mut State) {
        let now = Instant::now();
        let aged: Vec<NodeId> = st.lsas.iter().filter(|(_, (_, at))| now.duration_since(*at) >= AGE).map(|(o, _)| o.clone()).collect();
        for o in aged {
            if let Some((l, at)) = st.lsas.remove(&o) {
                st.gone.insert(o, (l.peers.into_iter().map(|(p, _)| p).collect(), at));
            }
        }
        // the graph: this node's links as it sees them, the others' as they announce them
        let mut adj: BTreeMap<NodeId, BTreeMap<NodeId, f64>> = BTreeMap::new();
        let mut edge = |a: &NodeId, b: &NodeId, ms: f64| {
            if a == b {
                return;
            }
            for (x, y) in [(a, b), (b, a)] {
                let e = adj.entry(x.clone()).or_default().entry(y.clone()).or_insert(ms);
                *e = e.min(ms);
            }
        };
        for (p, c) in &st.neighbors {
            edge(&self.me, p, c.rtt().as_secs_f64() * 1e3);
        }
        for (o, (l, _)) in &st.lsas {
            for (p, us) in &l.peers {
                edge(o, &NodeId(p.clone()), *us as f64 / 1e3);
            }
        }
        for class in 0..CLASSES {
            self.dijkstra(st, &adj, class as u8);
        }
    }

    /// Dijkstra from here for a class of traffic; each node's first hop.
    fn dijkstra(&self, st: &mut State, adj: &BTreeMap<NodeId, BTreeMap<NodeId, f64>>, class: u8) {
        let mut best: HashMap<NodeId, (f64, Option<NodeId>, Option<NodeId>)> = HashMap::new(); // cost, first hop, previous
        let mut heap = BinaryHeap::new();
        best.insert(self.me.clone(), (0.0, None, None));
        heap.push(Item(0.0, self.me.clone()));
        while let Some(Item(cost, at)) = heap.pop() {
            if best.get(&at).is_some_and(|b| cost > b.0) {
                continue;
            }
            let first = best.get(&at).and_then(|b| b.1.clone());
            for (to, ms) in adj.get(&at).into_iter().flatten() {
                // a link node control turned off is not used, unless it is the only link of one of
                // its ends (Round 29): then it is the last resort, so that the node is not cut off
                // and the setting can be put right through it (the cluster log has to reach it)
                let only = |x: &NodeId| adj.get(x).is_some_and(|m| m.len() == 1);
                let Some(f) = st.policy.of_class(class, &at, to).or_else(|| (only(&at) || only(to)).then_some(LAST_RESORT)) else { continue };
                let c = cost + (ms.max(0.05) + HOP) * f;
                if best.get(to).is_none_or(|b| c < b.0) {
                    let hop = first.clone().or_else(|| Some(to.clone()));
                    best.insert(to.clone(), (c, hop, Some(at.clone())));
                    heap.push(Item(c, to.clone()));
                }
            }
        }
        let ci = class as usize;
        st.next[ci].clear();
        st.paths[ci].clear();
        for (to, (cost, first, _)) in &best {
            let Some(first) = first else { continue };
            st.names.insert(hash(to), to.clone());
            st.next[ci].insert(hash(to), first.clone());
            let mut hops = vec![to.clone()];
            let mut at = to.clone();
            while let Some((_, _, Some(prev))) = best.get(&at) {
                if *prev == self.me {
                    break;
                }
                hops.push(prev.clone());
                at = prev.clone();
            }
            hops.reverse();
            st.paths[ci].insert(to.clone(), Path { to: to.clone(), hops, cost: *cost });
        }
    }

    /// Announces this node's links to its neighbours (every 5 s, and when one comes or goes).
    fn announce(self: &Arc<Self>) {
        let (lsa, to) = {
            let mut st = self.st();
            st.seq = now_ms().max(st.seq + 1);
            let peers = st.neighbors.iter().map(|(p, c)| (p.0.clone(), c.rtt().as_micros().min(u32::MAX as u128) as u32)).collect();
            let lsa = Lsa { origin: self.me.0.clone(), seq: st.seq, peers };
            (lsa, st.neighbors.values().cloned().collect::<Vec<_>>())
        };
        flood(lsa, to);
    }

    /// Keeps announcing, and forgets what is not announced any more.
    pub fn spawn_announce(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(ANNOUNCE).await;
                let Some(r) = weak.upgrade() else { break };
                {
                    let mut st = r.st();
                    r.recompute(&mut st);
                }
                r.announce();
            }
        });
    }

    /// An announcement from `from`: kept and passed on when it is new.
    pub fn lsa_in(&self, from: &NodeId, lsa: Lsa) {
        let origin = NodeId(lsa.origin.clone());
        if origin == self.me {
            return;
        }
        let to = {
            let mut st = self.st();
            if st.lsas.get(&origin).is_some_and(|(l, _)| l.seq >= lsa.seq) {
                return;
            }
            st.names.insert(hash(&origin), origin.clone());
            for (p, _) in &lsa.peers {
                let p = NodeId(p.clone());
                st.names.insert(hash(&p), p);
            }
            st.lsas.insert(origin.clone(), (lsa.clone(), Instant::now()));
            st.gone.remove(&origin);
            self.recompute(&mut st);
            st.neighbors.iter().filter(|(p, _)| *p != from && **p != origin).map(|(_, c)| c.clone()).collect::<Vec<_>>()
        };
        flood(lsa, to);
    }

    /// Sends a packet towards `to` (this node's own, or one passed on); false when it was dropped.
    fn send(&self, to: Hash, from: Hash, ttl: u8, class: u8, payload: &[u8]) -> bool {
        let mut st = self.st();
        let class = class.min(CLASSES as u8 - 1);
        let Some((next, conn)) = st.next[class as usize].get(&to).and_then(|n| st.neighbors.get(n).map(|c| (n.clone(), c.clone()))) else {
            st.dropped += 1;
            return false;
        };
        let mut b = Vec::with_capacity(HEADER + payload.len());
        b.push(VERSION);
        b.push(ttl);
        b.push(class);
        b.extend_from_slice(&to);
        b.extend_from_slice(&from);
        b.extend_from_slice(payload);
        let b = Bytes::from(b);
        if from != self.me_hash {
            st.forwarded += 1;
        }
        let fits = conn.max_datagram_size().is_some_and(|m| b.len() <= m);
        if fits && conn.send_datagram(b.clone()).is_ok() {
            return true;
        }
        // a stream of the link while datagrams cannot carry it (before the path's MTU is known)
        let tx = match st.tunnels.get(&next) {
            Some(tx) if !tx.is_closed() => tx.clone(),
            _ => {
                let tx = tunnel(conn);
                st.tunnels.insert(next, tx.clone());
                tx
            }
        };
        if tx.try_send(b).is_err() {
            st.dropped += 1;
            return false;
        }
        true
    }

    /// A packet from the direct link to `_from`: this node's, or passed on.
    pub fn packet_in(&self, _from: &NodeId, b: Bytes) {
        if b.len() < HEADER || b[0] != VERSION {
            return;
        }
        let ttl = b[1];
        let class = b[2].min(CLASSES as u8 - 1);
        let to: Hash = b[3..11].try_into().expect("8 bytes");
        let src: Hash = b[11..19].try_into().expect("8 bytes");
        if to == self.me_hash {
            let mut ib = self.inbox.lock().unwrap_or_else(|e| e.into_inner());
            if ib.q.len() >= QUEUE {
                drop(ib);
                self.st().dropped += 1;
                return;
            }
            ib.q.push_back((src, class, b.slice(HEADER..)));
            if let Some(w) = ib.waker.take() {
                w.wake();
            }
            return;
        }
        if ttl <= 1 {
            self.st().dropped += 1;
            return;
        }
        self.send(to, src, ttl - 1, class, &b[HEADER..]);
    }

    /// Reads the packets a neighbour sends on a stream of its link ([`tunnel`]).
    pub async fn serve_tunnel(self: Arc<Self>, from: NodeId, mut recv: RecvStream) {
        let mut len = [0u8; 2];
        loop {
            if recv.read_exact(&mut len).await.is_err() {
                break;
            }
            let n = u16::from_be_bytes(len) as usize;
            let mut b = vec![0u8; n];
            if recv.read_exact(&mut b).await.is_err() {
                break;
            }
            self.packet_in(&from, Bytes::from(b));
        }
    }
}

/// Sends an announcement to each of `to`.
fn flood(lsa: Lsa, to: Vec<Connection>) {
    if to.is_empty() {
        return;
    }
    let bytes = frame(&serde_json::json!({ "t": "lsa", "lsa": lsa }));
    for conn in to {
        let bytes = bytes.clone();
        tokio::spawn(async move {
            if let Ok((mut send, _recv)) = conn.open_bi().await {
                if send.write_all(&bytes).await.is_ok() {
                    let _ = send.finish();
                }
            }
        });
    }
}

/// A stream of `conn` for packets: a frame `tunnel`, then each packet as 2 bytes of length and itself.
fn tunnel(conn: Connection) -> tokio::sync::mpsc::Sender<Bytes> {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Bytes>(QUEUE);
    tokio::spawn(async move {
        let Ok((mut send, _recv)) = conn.open_bi().await else { return };
        if send.write_all(&frame(&serde_json::json!({ "t": "tunnel" }))).await.is_err() {
            return;
        }
        while let Some(p) = rx.recv().await {
            let len = (p.len() as u16).to_be_bytes();
            if send.write_all(&len).await.is_err() || send.write_all(&p).await.is_err() {
                break;
            }
        }
    });
    tx
}

/// The routed endpoint's socket: what it sends goes to the router, what the router has for this
/// node comes from it.
#[derive(Debug)]
pub struct VirtSocket {
    router: Arc<Router>,
}

impl VirtSocket {
    pub fn new(router: Arc<Router>) -> VirtSocket {
        VirtSocket { router }
    }
}

#[derive(Debug)]
struct Always;

impl UdpPoller for Always {
    fn poll_writable(self: Pin<&mut Self>, _cx: &mut Context) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

impl AsyncUdpSocket for VirtSocket {
    fn create_io_poller(self: Arc<Self>) -> Pin<Box<dyn UdpPoller>> {
        Box::pin(Always)
    }

    fn try_send(&self, t: &Transmit) -> io::Result<()> {
        // a packet without a path is lost, as on a network: QUIC sends it again
        if let Some(to) = hash_of(&t.destination) {
            let class = class_of(&t.destination);
            match t.segment_size {
                Some(s) if s > 0 && s < t.contents.len() => {
                    for c in t.contents.chunks(s) {
                        self.router.send(to, self.router.me_hash, TTL, class, c);
                    }
                }
                _ => {
                    self.router.send(to, self.router.me_hash, TTL, class, t.contents);
                }
            }
        }
        Ok(())
    }

    fn poll_recv(&self, cx: &mut Context, bufs: &mut [io::IoSliceMut<'_>], meta: &mut [RecvMeta]) -> Poll<io::Result<usize>> {
        let mut ib = self.router.inbox.lock().unwrap_or_else(|e| e.into_inner());
        let mut n = 0;
        while n < bufs.len().min(meta.len()) {
            let Some((from, class, b)) = ib.q.pop_front() else { break };
            let len = b.len().min(bufs[n].len());
            bufs[n][..len].copy_from_slice(&b[..len]);
            let mut m = RecvMeta::default();
            m.addr = addr_of_class(from, class);
            m.len = len;
            m.stride = len;
            meta[n] = m;
            n += 1;
        }
        if n == 0 {
            ib.waker = Some(cx.waker().clone());
            return Poll::Pending;
        }
        Poll::Ready(Ok(n))
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        Ok(addr_of(self.router.me_hash))
    }

    fn may_fragment(&self) -> bool {
        false
    }
}
