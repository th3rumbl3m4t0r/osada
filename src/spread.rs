//! The files service on several nodes (Round 26's end, D-R5): one leader takes the writes, the
//! other files nodes (replicas) keep its databases (osada1::repl) and answer reads; an edge spreads
//! the requests as node control says (`files_service.mode`), with health checks.
//!
//! - Every node checks every other one (stream `files-health`) every `every_ms` while there is
//!   more than one files node: down after `fails` missed in a row, up after `passes`. Its answer:
//!   is it a files node, its role, the term and leader it knows, how far its databases are, whether
//!   it sees the leader.
//! - The leader is sticky. A files node takes over (term + 1, kept in `files-service.json`) only
//!   when it sees the leader down, it has the most of the databases among the files nodes it sees,
//!   it reaches a majority of all the cluster's nodes, and none of them sees the leader. A node that
//!   sees a newer term follows it. A leader that cannot reach a majority stops taking writes.
//!   A handover ("make leader" in admin → files) moves it without a loss.
//! - A replica pulls the leader's changes (stream `files-db`), a snapshot when it is too far behind
//!   or follows another leader; its own changes (a GET's side effects) go to the leader. The wiki's
//!   pictures are copied every 30 s.
//! - Homes on one node's disk (`files_disk`, the drop-in's node) are reached from the other files
//!   nodes through stream `vfs` (a seeking reader for ranges); those in a storage group, through the
//!   group (every files node reaches it).
//! - At an edge: writes and everything not on the read list go to the leader; reads to any healthy
//!   files node by the mode; a client's next read waits for its last write (`x-osada-seq`,
//!   `x-osada-min-seq`).
//! - The cluster log (the voters) does not move with it: changes of the directory wait for it.

use std::{
    collections::{BTreeMap, HashMap},
    io,
    net::IpAddr,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
    },
    task::{Context, Poll},
    time::{Duration, Instant},
};

use async_trait::async_trait;
use axum::{
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use futures_util::{FutureExt, StreamExt, future::BoxFuture};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncSeek, ReadBuf};

use crate::{
    link::{self, Link, StreamHandler},
    node::Node,
    osada1::{
        App,
        repl::{self, Entry, LOG},
        vfs::{Backend, ByteStream, Entry as FsEntry, FsError, ReadSeek, RelPath, Space},
    },
    placement::{FilesService, NodeId, Placement, SpreadMode},
};

/// Health, sessions, handover.
pub const HEALTH: &str = "files-health";
/// The databases' changes, snapshots, the wiki's pictures (bulk traffic).
pub const DB: &str = "files-db";
/// A home on another node's disk (bulk traffic).
pub const VFS: &str = "vfs";

const PULL_WAIT: Duration = Duration::from_secs(15);
/// How long a write's answer waits for a replica to have it.
const SEMI_SYNC: Duration = Duration::from_secs(2);
/// How long a read on a replica waits for the client's last write.
const READ_WAIT: Duration = Duration::from_secs(1);
const SESSION_TTL: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Not a files node.
    Off,
    /// The only files node: as ever, nothing recorded.
    Single,
    Leader,
    Replica,
    /// A files node without a leader to follow (yet), or a leader cut off from the majority.
    Follower,
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Role::Off => "off",
            Role::Single => "single",
            Role::Leader => "leader",
            Role::Replica => "replica",
            Role::Follower => "follower",
        }
    }
}

/// A node's answer to a health check.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Report {
    #[serde(default)]
    pub files: bool,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub term: u64,
    #[serde(default)]
    pub leader: Option<String>,
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub seq_term: u64,
    /// its files service runs with data (a new replica: once it has its first snapshot)
    #[serde(default)]
    pub synced: bool,
    /// its checks see the leader
    #[serde(default)]
    pub leader_up: bool,
    /// requests it answered
    #[serde(default)]
    pub served: u64,
}

#[derive(Default)]
struct Peer {
    up: bool,
    /// answered at least once since the start
    known: bool,
    misses: u32,
    passes: u32,
    rtt_ms: f64,
    report: Option<Report>,
    /// requests this edge has open there
    inflight: Arc<AtomicUsize>,
}

struct St {
    term: u64,
    leader: Option<NodeId>,
    peers: BTreeMap<NodeId, Peer>,
    /// checks in a row without a majority, as leader
    lonely: u32,
    /// a handover under way, to this node
    handover: Option<NodeId>,
    started: Instant,
    /// what each replica has (its last pull), on the leader
    acks: BTreeMap<NodeId, (u64, Instant)>,
}

pub struct Spread {
    node: Arc<Node>,
    link: Arc<Link>,
    me: NodeId,
    /// where files-service.json is kept
    dir: PathBuf,
    st: Mutex<St>,
    role: tokio::sync::watch::Sender<Role>,
    app: Mutex<Option<Weak<App>>>,
    synced: AtomicBool,
    /// the next pull asks for a snapshot
    resync: AtomicBool,
    pub served: AtomicU64,
    rr: AtomicUsize,
    /// at an edge: each client's last write
    clients: Mutex<HashMap<u64, (u64, Instant)>>,
    /// sessions other nodes hold, by the token's hash
    sessions: Mutex<HashMap<String, (Option<crate::osada1::auth::Person>, Instant)>>,
    /// the wiki's pictures changed at the leader (a replica fetches them)
    pics_dirty: AtomicBool,
    /// node control's files nodes and mode, as of the last round (an edge asks per request)
    seen: Mutex<(Vec<NodeId>, SpreadMode)>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

impl Spread {
    /// The files service's state on this node; its checks run while there is more than one files
    /// node. `dir`: the node's data folder.
    pub fn start(node: Arc<Node>, dir: PathBuf) -> Arc<Spread> {
        let saved: Value = std::fs::read(dir.join("files-service.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let s = Arc::new(Spread {
            link: node.link_handle(),
            me: node.me().clone(),
            node,
            dir,
            st: Mutex::new(St {
                term: saved["term"].as_u64().unwrap_or(0),
                leader: saved["leader"].as_str().map(|l| NodeId(l.to_string())),
                peers: BTreeMap::new(),
                lonely: 0,
                handover: None,
                started: Instant::now(),
                acks: BTreeMap::new(),
            }),
            role: tokio::sync::watch::channel(Role::Off).0,
            app: Mutex::new(None),
            synced: AtomicBool::new(false),
            resync: AtomicBool::new(false),
            served: AtomicU64::new(0),
            rr: AtomicUsize::new(0),
            clients: Mutex::new(HashMap::new()),
            sessions: Mutex::new(HashMap::new()),
            pics_dirty: AtomicBool::new(false),
            seen: Mutex::new((Vec::new(), SpreadMode::Failover)),
        });
        tokio::spawn(s.clone().run());
        tokio::spawn(s.clone().pull_loop());
        tokio::spawn(s.clone().push_loop());
        tokio::spawn(s.clone().wiki_loop());
        s
    }

    fn st(&self) -> std::sync::MutexGuard<'_, St> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn me(&self) -> &NodeId {
        &self.me
    }

    pub fn role(&self) -> Role {
        *self.role.borrow()
    }

    fn set_role(&self, r: Role) {
        let was = self.role.send_replace(r);
        if was != r {
            match r {
                Role::Leader => LOG.lead(self.st().term),
                _ => LOG.follow(),
            }
            if was != Role::Off || r != Role::Single {
                let (term, leader) = {
                    let st = self.st();
                    (st.term, st.leader.clone())
                };
                tracing::info!("files service: {} → {} (term {term}, leader {})", was.name(), r.name(), leader.as_ref().map_or("none".into(), |l| self.label(l)));
            }
        }
    }

    /// The App of the files service here, once it runs; `synced`: it has data (not a new replica
    /// waiting for its first snapshot).
    pub fn attach(&self, app: &Arc<App>, synced: bool) {
        *self.app.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::downgrade(app));
        self.synced.store(synced, Relaxed);
    }

    fn app(&self) -> Option<Arc<App>> {
        self.app.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(Weak::upgrade)
    }

    fn placement(&self) -> Placement {
        self.node.cluster_state().placement
    }

    /// The files nodes and the mode as of the last round (cheap: per request).
    fn seen(&self) -> (Vec<NodeId>, SpreadMode) {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn label(&self, n: &NodeId) -> String {
        self.placement().node_label(n)
    }

    /// More than one files node: changes go between them.
    pub fn spread_on(&self) -> bool {
        !matches!(self.role(), Role::Off | Role::Single) || self.seen().0.len() > 1
    }

    /// This node does what only the leader does (or it is the only files node).
    pub fn leading(&self) -> bool {
        matches!(self.role(), Role::Leader | Role::Single | Role::Off)
    }

    /// Whether this node is one of the files service's (its App should run here).
    pub fn wanted_here(&self) -> bool {
        let f = self.seen().0;
        f.len() > 1 && f.contains(&self.me)
    }

    /// The leader, while there is more than one files node and it is up (else None: home as ever).
    pub fn leader_now(&self) -> Option<NodeId> {
        if self.seen().0.len() <= 1 {
            return None;
        }
        let st = self.st();
        let l = st.leader.clone()?;
        (l == self.me || st.peers.get(&l).is_some_and(|x| x.up)).then_some(l)
    }

    fn save(&self, st: &St) {
        let tmp = self.dir.join(".files-service.json.tmp");
        let v = json!({ "term": st.term, "leader": st.leader.as_ref().map(|l| l.0.clone()) });
        if std::fs::write(&tmp, v.to_string()).is_ok() {
            let _ = std::fs::rename(&tmp, self.dir.join("files-service.json"));
        }
    }

    fn report(&self) -> Report {
        let p = self.placement();
        let st = self.st();
        let pos = LOG.position();
        // the leader is up when it answers and still leads (Round 29: a leader cut off but for one
        // node, through a link node control turned off, stepped down for want of a majority, and
        // that node, still seeing it answer, kept every other from taking over: no leader at all)
        let leader_up = st.leader.as_ref().is_some_and(|l| {
            *l == self.me && self.role() == Role::Leader
                || st.peers.get(l).is_some_and(|x| x.up && x.report.as_ref().is_none_or(|r| r.role == "leader"))
        });
        Report {
            files: p.files_nodes().contains(&self.me),
            role: self.role().name().into(),
            term: st.term,
            leader: st.leader.as_ref().map(|l| l.0.clone()),
            seq: pos.0,
            seq_term: pos.1,
            synced: self.synced.load(Relaxed) && self.app().is_some(),
            leader_up,
            served: self.served.load(Relaxed),
        }
    }

    // ---- health and the leader ----------------------------------------------

    async fn run(self: Arc<Self>) {
        let mut last_pos = (u64::MAX, 0);
        loop {
            let p = self.placement();
            let fs = p.files_service.clone();
            let fnodes = p.files_nodes();
            *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = (fnodes.clone(), fs.mode);
            let every = Duration::from_millis(fs.every_ms.clamp(250, 60_000));
            if fnodes.len() <= 1 {
                // one files node: as ever, nothing recorded, no checks
                let r = if fnodes.first() == Some(&self.me) { Role::Single } else { Role::Off };
                LOG.set_on(false);
                self.set_role(r);
                tokio::time::sleep(every.max(Duration::from_secs(5))).await;
                continue;
            }
            self.check(&p, every, &fs).await;
            self.decide(&p, &fnodes, &fs, every);
            // where this node's databases are, for a start
            if let Some(app) = self.app() {
                let pos = LOG.position();
                if pos != last_pos && self.synced.load(Relaxed) {
                    repl::write_position(&app.cfg.data, pos);
                    last_pos = pos;
                }
            }
            tokio::time::sleep(every).await;
        }
    }

    async fn check(&self, p: &Placement, every: Duration, fs: &FilesService) {
        let wait = every.clamp(Duration::from_millis(500), Duration::from_secs(5));
        let others: Vec<NodeId> = p.nodes.keys().filter(|n| **n != self.me).cloned().collect();
        let asks = others.iter().map(|n| {
            let link = self.link.clone();
            let n = n.clone();
            async move {
                let t0 = Instant::now();
                let r = tokio::time::timeout(wait, async {
                    let (mut send, mut recv) = link.open_stream(&n, HEALTH, json!({ "op": "health" })).await.map_err(|e| e.0)?;
                    let _ = send.finish();
                    let v = link::read_head(&mut recv).await.map_err(|e| e.0)?;
                    serde_json::from_value::<Report>(v).map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|_| Err("no answer in time".into()));
                (n, r, t0.elapsed())
            }
        });
        let results = futures_util::future::join_all(asks).await;
        let mut st = self.st();
        st.peers.retain(|n, _| p.nodes.contains_key(n));
        for (n, r, took) in results {
            let x = st.peers.entry(n.clone()).or_default();
            match r {
                Ok(rep) => {
                    x.misses = 0;
                    x.passes += 1;
                    x.rtt_ms = took.as_secs_f64() * 1000.0;
                    x.report = Some(rep);
                    if !x.up && (x.passes >= fs.passes || !x.known) {
                        x.up = true;
                        if x.known {
                            tracing::info!("files service: {} is up again", p.node_label(&n));
                        }
                    }
                    x.known = true;
                }
                Err(_) => {
                    x.passes = 0;
                    x.misses += 1;
                    if x.up && x.misses >= fs.fails {
                        x.up = false;
                        tracing::warn!("files service: {} is down ({} checks missed)", p.node_label(&n), x.misses);
                    }
                }
            }
        }
    }

    fn decide(&self, p: &Placement, fnodes: &[NodeId], fs: &FilesService, every: Duration) {
        let me = self.me.clone();
        let order = |n: &NodeId| fnodes.iter().position(|x| x == n).unwrap_or(usize::MAX);
        let role = self.role();
        let mut st = self.st();
        let reports: Vec<(NodeId, Report)> = st.peers.iter().filter(|(_, x)| x.up).filter_map(|(id, x)| x.report.clone().map(|r| (id.clone(), r))).collect();
        // the newest term anyone reports; two leaders at one term: the first in the order
        let mut changed = false;
        for (id, r) in &reports {
            let their = r.leader.clone().map(NodeId);
            if r.term > st.term && their.is_some() {
                st.term = r.term;
                st.leader = their;
                changed = true;
            } else if r.term == st.term && r.role == "leader" && st.leader.as_ref() != Some(id) && st.leader.as_ref().is_none_or(|l| order(id) < order(l) || (*l != me && !st.peers.get(l).is_some_and(|x| x.up))) {
                st.leader = Some(id.clone());
                changed = true;
            }
        }
        if changed {
            self.save(&st);
        }
        if !fnodes.contains(&me) || self.app().is_none() {
            // not a files node, or its files service not running yet (a new replica waits for its
            // first snapshot: Replica, so it pulls one)
            let r = if !fnodes.contains(&me) {
                Role::Off
            } else if st.leader.as_ref().is_some_and(|l| *l != me && st.peers.get(l).is_some_and(|x| x.up)) {
                Role::Replica
            } else {
                Role::Follower
            };
            drop(st);
            self.set_role(r);
            return;
        }
        LOG.set_on(true);
        let total = p.nodes.len().max(1);
        let reach = 1 + st.peers.iter().filter(|(id, x)| x.up && p.nodes.contains_key(*id)).count();
        let majority = reach * 2 > total;
        let grace = st.started.elapsed() > every * (fs.fails + 1);
        let leader_down = |st: &St, l: &NodeId| *l != me && st.peers.get(l).is_none_or(|x| !x.up && (x.misses >= fs.fails || !x.known && grace));
        let next = match role {
            Role::Leader => {
                if st.leader.as_ref() != Some(&me) {
                    // another leads now (a newer term, or the first in the order at the same one)
                    self.resync.store(true, Relaxed);
                    Role::Replica
                } else if !majority {
                    st.lonely += 1;
                    if st.lonely >= fs.fails {
                        tracing::warn!("files service: this leader reaches {reach} of {total} nodes, not a majority: no writes until it does");
                        Role::Follower
                    } else {
                        Role::Leader
                    }
                } else {
                    st.lonely = 0;
                    Role::Leader
                }
            }
            Role::Single | Role::Off if st.leader.is_none() || st.leader.as_ref() == Some(&me) => {
                // a second files node came: this one went on alone so far, so it leads (a new term)
                if role == Role::Single {
                    st.term += 1;
                    st.leader = Some(me.clone());
                    self.save(&st);
                    Role::Leader
                } else {
                    Role::Follower
                }
            }
            _ => match st.leader.clone() {
                Some(l) if l == me => {
                    // the leader as this node last knew it (before a start, or after losing the
                    // majority): again once it reaches a majority and nobody has a newer term
                    if st.handover.is_none() && majority && (grace || reports.iter().all(|(_, r)| r.term <= st.term)) {
                        if !LOG.exact() {
                            st.term += 1;
                            self.save(&st);
                        }
                        Role::Leader
                    } else {
                        Role::Follower
                    }
                }
                Some(l) if !leader_down(&st, &l) => {
                    if st.peers.get(&l).is_some_and(|x| x.up) {
                        Role::Replica
                    } else {
                        Role::Follower
                    }
                }
                _ => {
                    // nobody leads, or the leader is down: take over with the most, a majority,
                    // and no node seeing the leader
                    let seen_up = st.leader.as_ref().is_some_and(|l| reports.iter().any(|(_, r)| r.leader_up && r.leader.as_deref() == Some(l.0.as_str())));
                    let pos = LOG.position();
                    let mine = (pos.1, pos.0);
                    let best = reports
                        .iter()
                        .filter(|(id, r)| fnodes.contains(id) && r.files && r.synced)
                        .all(|(id, r)| (r.seq_term, r.seq) < mine || ((r.seq_term, r.seq) == mine && order(&me) < order(id)));
                    if grace && majority && !seen_up && best && self.synced.load(Relaxed) {
                        let was = st.leader.as_ref().map(|l| p.node_label(l));
                        st.term += 1;
                        st.leader = Some(me.clone());
                        self.save(&st);
                        tracing::warn!("files service: {} leads now (term {}; the leader was {}), at {}/{}", p.node_label(&me), st.term, was.unwrap_or_else(|| "none".into()), pos.0, pos.1);
                        Role::Leader
                    } else {
                        Role::Follower
                    }
                }
            },
        };
        drop(st);
        self.set_role(next);
    }

    // ---- what other nodes ask -------------------------------------------------

    /// The `files-health` stream: health, a session's person, a handover's last step.
    pub fn health_server(self: &Arc<Self>) -> StreamHandler {
        let s = self.clone();
        Arc::new(move |peer: NodeId, _kind: String, head: Value, mut send: quinn::SendStream, _recv: quinn::RecvStream| {
            let s = s.clone();
            async move {
                let answer = match head["op"].as_str().unwrap_or_default() {
                    "health" => serde_json::to_value(s.report()).unwrap_or_default(),
                    "who" => {
                        let hash = head["hash"].as_str().unwrap_or_default();
                        json!({ "person": s.local_person(hash), "session": s.node.own_session_by_hash(hash) })
                    }
                    "take" => {
                        let r = s.take(&peer, head["term"].as_u64().unwrap_or(0));
                        json!({ "ok": r.is_ok(), "error": r.err() })
                    }
                    _ => json!({ "error": "no such op" }),
                };
                let _ = link::write_head(&mut send, answer).await;
                let _ = send.finish();
            }
            .boxed()
        })
    }

    /// The handover's last step, at the node it goes to: from the leader, the next term.
    fn take(&self, from: &NodeId, term: u64) -> Result<(), String> {
        let mut st = self.st();
        if st.leader.as_ref() != Some(from) || term != st.term + 1 {
            return Err("not from the leader, or not its next term".into());
        }
        if self.app().is_none() || !self.synced.load(Relaxed) {
            return Err("the files service does not run here".into());
        }
        st.term = term;
        st.leader = Some(self.me.clone());
        self.save(&st);
        drop(st);
        tracing::info!("files service: handed over to this node (term {term})");
        self.set_role(Role::Leader);
        Ok(())
    }

    /// Moves the leader to `to` (admin): writes stop here, `to` catches up, then takes the next term.
    pub async fn handover(self: &Arc<Self>, to: &NodeId) -> Result<(), String> {
        if self.role() != Role::Leader {
            return Err("this node does not lead the files service".into());
        }
        if *to == self.me {
            return Err("it leads already".into());
        }
        if !self.placement().files_nodes().contains(to) {
            return Err("that node is not one of the files service's".into());
        }
        let term = {
            let mut st = self.st();
            match st.peers.get(to) {
                Some(x) if x.up && x.report.as_ref().is_some_and(|r| r.synced) => {}
                Some(x) => return Err(format!("that node is not up with the files service (up: {}, its files service: {})", x.up, x.report.as_ref().map_or("unknown", |r| if r.synced { "runs" } else { "not yet" }))),
                None => return Err("that node is not checked yet".into()),
            }
            st.handover = Some(to.clone());
            st.term
        };
        // no more writes here; wait for it to have everything
        self.set_role(Role::Follower);
        let target = LOG.position();
        let t0 = Instant::now();
        let caught_up = loop {
            let has = self.st().acks.get(to).map(|a| a.0).unwrap_or(0);
            if has >= target.0 {
                break true;
            }
            if t0.elapsed() > Duration::from_secs(30) {
                break false;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        let r = if caught_up {
            match self.ask(to, HEALTH, json!({ "op": "take", "term": term + 1 })).await {
                Ok(v) if v["ok"].as_bool() == Some(true) => {
                    let mut st = self.st();
                    st.term = term + 1;
                    st.leader = Some(to.clone());
                    self.save(&st);
                    Ok(())
                }
                Ok(v) => Err(v["error"].as_str().unwrap_or("refused").to_string()),
                Err(e) => Err(e),
            }
        } else {
            Err("it did not catch up within 30 s".into())
        };
        self.st().handover = None;
        match &r {
            Ok(()) => self.set_role(Role::Replica),
            Err(_) => self.set_role(Role::Leader),
        }
        r
    }

    async fn ask(&self, peer: &NodeId, kind: &str, head: Value) -> Result<Value, String> {
        let (mut send, mut recv) = self.link.open_stream(peer, kind, head).await.map_err(|e| e.0)?;
        let _ = send.finish();
        tokio::time::timeout(Duration::from_secs(10), link::read_head(&mut recv)).await.map_err(|_| "no answer in time".to_string())?.map_err(|e| e.0)
    }

    // ---- sessions held on other nodes --------------------------------------------

    /// Whether `n` keeps the secrets of the root OU (where the accounts without their own are).
    fn holds_secrets(&self, p: &Placement, n: &NodeId) -> bool {
        p.secret_holders(crate::cluster::ROOT_OU).is_ok_and(|s| s.nodes.contains(n))
    }

    /// A node with a link from here that keeps the root OU's secrets: the nearest.
    fn secret_holder(&self, p: &Placement) -> Option<NodeId> {
        let holders = p.secret_holders(crate::cluster::ROOT_OU).ok()?.nodes;
        let peers = self.link.peers();
        let rtts: HashMap<NodeId, Duration> = self.link.counters().into_iter().map(|(n, _, _, r)| (n, r)).collect();
        let rtt = |n: &NodeId| rtts.get(n).copied().unwrap_or(Duration::MAX);
        holders.into_iter().filter(|n| *n != self.me && peers.contains(n)).min_by_key(rtt)
    }

    fn local_person(&self, hash: &str) -> Value {
        let Some((s, u)) = self.node.session_by_hash(hash) else { return Value::Null };
        json!({
            "sub": u.id, "name": u.name, "admin": self.node.runs_cluster(&u), "staff": self.node.has_any_role(&u),
            "outside": u.outside, "disabled": u.disabled, "started": (s.started / 1000) as i64,
        })
    }

    /// A session another node holds (looked up by `prefetch_session`), by the token's hash.
    pub fn person_by_hash(&self, hash: &str) -> Option<crate::osada1::auth::Person> {
        let m = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        m.get(hash).filter(|(_, t)| t.elapsed() < SESSION_TTL).and_then(|(p, _)| p.clone())
    }

    /// A request's session, when this node does not hold it: asked of the other nodes (the leader,
    /// the edge that holds it), kept 30 s.
    async fn prefetch_session(&self, headers: &HeaderMap) {
        let Some(token) = crate::osada1::auth::cookie_token(headers) else { return };
        if self.node.session(&token).is_some() {
            return;
        }
        let hash = hex::encode(<sha2::Sha256 as sha2::Digest>::digest(token.as_bytes()));
        {
            let m = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((p, t)) = m.get(&hash) {
                if t.elapsed() < if p.is_some() { SESSION_TTL } else { Duration::from_secs(5) } {
                    return;
                }
            }
        }
        let p = self.placement();
        let asks = p.nodes.keys().filter(|n| **n != self.me).map(|n| {
            let n = n.clone();
            let hash = hash.clone();
            async move { self.ask(&n, HEALTH, json!({ "op": "who", "hash": hash })).await.ok().filter(|v| v["person"].is_object()) }.boxed()
        });
        let mut found = None;
        let mut all: futures_util::stream::FuturesUnordered<_> = asks.collect();
        let deadline = tokio::time::sleep(Duration::from_secs(3));
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                r = all.next() => match r {
                    Some(Some(v)) => { found = Some(v); break; }
                    Some(None) => continue,
                    None => break,
                },
                _ = &mut deadline => break,
            }
        }
        // the node's own pages (admin, chat, account) know the session too (Round 29)
        if let Some(sess) = found.as_ref().and_then(|v| serde_json::from_value::<crate::node::Session>(v["session"].clone()).ok()) {
            self.node.borrow_session(&hash, sess);
        }
        let found = found.map(|v| v["person"].clone());
        let person = found.map(|v| crate::osada1::auth::Person {
            sub: v["sub"].as_str().unwrap_or_default().into(),
            name: v["name"].as_str().unwrap_or_default().into(),
            admin: v["admin"].as_bool().unwrap_or(false),
            staff: v["staff"].as_bool().unwrap_or(false),
            outside: v["outside"].as_str().unwrap_or_default().into(),
            disabled: v["disabled"].as_bool().unwrap_or(false),
            started: v["started"].as_i64().unwrap_or(0),
        });
        let mut m = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        if m.len() > 10_000 {
            m.retain(|_, (_, t)| t.elapsed() < SESSION_TTL);
        }
        m.insert(hash, (person, Instant::now()));
    }

    // ---- the databases: pulled by replicas, pushed to the leader ------------------

    fn may_files(&self, peer: &NodeId) -> bool {
        self.placement().files_nodes().contains(peer)
    }

    /// The `files-db` stream, at the node asked: pull (changes or a snapshot), push (a replica's own
    /// changes), the wiki's pictures.
    pub fn db_server(self: &Arc<Self>) -> StreamHandler {
        let s = self.clone();
        Arc::new(move |peer: NodeId, _kind: String, head: Value, mut send: quinn::SendStream, mut recv: quinn::RecvStream| {
            let s = s.clone();
            async move {
                let app = s.app();
                let (Some(app), true) = (app, s.may_files(&peer)) else {
                    let _ = link::write_head(&mut send, json!({ "error": "the files service does not run here" })).await;
                    let _ = send.finish();
                    return;
                };
                match head["op"].as_str().unwrap_or_default() {
                    "pull" => s.serve_pull(app, peer, head, send).await,
                    "push" => {
                        let r = s.serve_push(&app, &head, &mut recv).await;
                        let _ = link::write_head(&mut send, json!({ "ok": r.is_ok(), "error": r.err() })).await;
                        let _ = send.finish();
                    }
                    "wiki-list" => {
                        let list = wiki_list(&app.cfg.data.join("wiki"));
                        let _ = link::write_head(&mut send, json!({ "files": list })).await;
                        let _ = send.finish();
                    }
                    "wiki-get" => {
                        let rel = head["path"].as_str().unwrap_or_default();
                        let ok = rel.split('/').count() == 2 && rel.split('/').all(crate::osada1::vfs::valid_name);
                        match ok.then(|| std::fs::read(app.cfg.data.join("wiki").join(rel))) {
                            Some(Ok(b)) => {
                                if link::write_head(&mut send, json!({ "len": b.len() })).await.is_ok() {
                                    let _ = send.write_all(&b).await;
                                }
                            }
                            _ => {
                                let _ = link::write_head(&mut send, json!({ "error": "not found" })).await;
                            }
                        }
                        let _ = send.finish();
                    }
                    _ => {
                        let _ = send.reset(1u32.into());
                    }
                }
            }
            .boxed()
        })
    }

    async fn serve_pull(&self, app: Arc<App>, peer: NodeId, head: Value, mut send: quinn::SendStream) {
        // while handing over, the node it goes to still pulls the last of it from here
        if self.role() != Role::Leader && self.st().handover.is_none() {
            let l = self.st().leader.clone();
            let _ = link::write_head(&mut send, json!({ "error": "not the leader", "leader": l.map(|l| l.0) })).await;
            let _ = send.finish();
            return;
        }
        let (seq, term) = (head["seq"].as_u64().unwrap_or(0), head["term"].as_u64().unwrap_or(0));
        let wait = Duration::from_millis(head["wait_ms"].as_u64().unwrap_or(15_000).min(30_000));
        let mut list = if head["snapshot"].as_bool() == Some(true) { None } else { LOG.since(seq, term) };
        if list.is_some() {
            // it has everything up to seq
            self.st().acks.insert(peer.clone(), (seq, Instant::now()));
            LOG.ack(seq);
            if list.as_ref().is_some_and(|l| l.is_empty()) {
                LOG.wait_above(seq, wait).await;
                list = LOG.since(seq, term);
            }
        }
        match list {
            Some(entries) => {
                let heads: Vec<Value> = entries.iter().map(|e| json!({ "seq": e.seq, "term": e.term, "db": e.db, "len": e.cs.len() })).collect();
                if link::write_head(&mut send, json!({ "entries": heads })).await.is_err() {
                    return;
                }
                for e in &entries {
                    if send.write_all(&e.cs).await.is_err() {
                        return;
                    }
                }
                let _ = send.finish();
            }
            None => {
                let label = self.label(&peer);
                let tmp = app.tmp_dir().join(format!("snap-{}", crate::osada1::crypto::random_token(6)));
                let (a, t) = (app.clone(), tmp.clone());
                let snap = tokio::task::spawn_blocking(move || repl::snapshot(&a, &t)).await.map_err(|e| e.to_string()).and_then(|r| r);
                let (pos, files) = match snap {
                    Ok(x) => x,
                    Err(e) => {
                        tracing::warn!("files service: a snapshot for {label}: {e}");
                        let _ = link::write_head(&mut send, json!({ "error": e })).await;
                        let _ = std::fs::remove_dir_all(&tmp);
                        return;
                    }
                };
                let key = std::fs::read(app.cfg.data.join("secret.key")).unwrap_or_default();
                let dbs: Vec<Value> = files.iter().map(|(db, f)| json!({ "db": db, "len": std::fs::metadata(f).map(|m| m.len()).unwrap_or(0) })).collect();
                let total: u64 = dbs.iter().filter_map(|d| d["len"].as_u64()).sum();
                let cfg = json!({
                    "public_url": app.cfg.public_url, "host": app.cfg.host, "secure_cookie": app.cfg.secure_cookie,
                    "maildot_url": app.cfg.maildot_url, "oidc_issuer": app.cfg.oidc_issuer,
                });
                let tr = crate::transfers::start("files-snapshot", format!("files service: the databases to {label}"), None, Some(&peer.0), total);
                let h = json!({ "snapshot": true, "pos": [pos.0, pos.1], "dbs": dbs, "key_len": key.len(), "cfg": cfg });
                let mut ok = link::write_head(&mut send, h).await.is_ok() && send.write_all(&key).await.is_ok();
                for (_, f) in &files {
                    if !ok {
                        break;
                    }
                    match tokio::fs::read(f).await {
                        Ok(b) => {
                            ok = send.write_all(&b).await.is_ok();
                            tr.moved(b.len() as u64);
                        }
                        Err(_) => ok = false,
                    }
                }
                let _ = send.finish();
                let _ = std::fs::remove_dir_all(&tmp);
                if ok {
                    tracing::info!("files service: a snapshot of the databases to {label} ({total} bytes, at {}/{})", pos.0, pos.1);
                    tr.finish();
                } else {
                    tr.fail("the stream broke");
                }
            }
        }
    }

    async fn serve_push(&self, app: &Arc<App>, head: &Value, recv: &mut quinn::RecvStream) -> Result<(), String> {
        if self.role() != Role::Leader {
            return Err("not the leader".into());
        }
        let items: Vec<(String, usize)> = head["items"].as_array().map(|l| l.iter().map(|i| (i["db"].as_str().unwrap_or_default().to_string(), i["len"].as_u64().unwrap_or(0) as usize)).collect()).unwrap_or_default();
        let mut got = Vec::new();
        for (db, len) in items {
            if len > 64 << 20 {
                return Err("too big".into());
            }
            let mut b = vec![0u8; len];
            recv.read_exact(&mut b).await.map_err(|e| e.to_string())?;
            got.push((db, b));
        }
        let a = app.clone();
        tokio::task::spawn_blocking(move || {
            for (db, cs) in got {
                if let Err(e) = repl::apply_entry(&a, &db, &cs, true) {
                    tracing::warn!("files service: a replica's change to {db}: {e}");
                }
            }
        })
        .await
        .map_err(|e| e.to_string())
    }

    /// Reads a snapshot's databases into `dir`: (position, files, secret.key, the leader's settings).
    async fn read_snapshot(recv: &mut quinn::RecvStream, h: &Value, dir: &Path) -> Result<((u64, u64), Vec<(String, PathBuf)>, Vec<u8>, Value), String> {
        let _ = std::fs::remove_dir_all(dir);
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let pos = (h["pos"][0].as_u64().unwrap_or(0), h["pos"][1].as_u64().unwrap_or(0));
        let mut key = vec![0u8; h["key_len"].as_u64().unwrap_or(0).min(4096) as usize];
        recv.read_exact(&mut key).await.map_err(|e| e.to_string())?;
        let mut files = Vec::new();
        for (i, d) in h["dbs"].as_array().cloned().unwrap_or_default().iter().enumerate() {
            let db = d["db"].as_str().unwrap_or_default().to_string();
            let mut left = d["len"].as_u64().unwrap_or(0);
            let p = dir.join(format!("{i}.db"));
            let mut f = tokio::fs::File::create(&p).await.map_err(|e| e.to_string())?;
            let mut buf = vec![0u8; 256 << 10];
            while left > 0 {
                let n = (left as usize).min(buf.len());
                recv.read_exact(&mut buf[..n]).await.map_err(|e| e.to_string())?;
                tokio::io::AsyncWriteExt::write_all(&mut f, &buf[..n]).await.map_err(|e| e.to_string())?;
                left -= n as u64;
            }
            tokio::io::AsyncWriteExt::flush(&mut f).await.map_err(|e| e.to_string())?;
            files.push((db, p));
        }
        Ok((pos, files, key, h["cfg"].clone()))
    }

    /// A new replica's data: a snapshot from the leader into `data` (shelf.db, the catalogs,
    /// secret.key, files-app.json), once there is a leader to ask. Returns the leader's settings.
    pub async fn bootstrap(&self, data: &Path) -> Value {
        let mut said = false;
        loop {
            if self.role() == Role::Replica {
                let leader = self.st().leader.clone();
                if let Some(l) = leader {
                    match self.fetch_first(&l, data).await {
                        Ok(cfg) => return cfg,
                        Err(e) => tracing::warn!("files service: the first snapshot from {}: {e}", self.label(&l)),
                    }
                }
            } else if !said {
                tracing::info!("files service: this node waits for a leader to copy the databases from");
                said = true;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }

    async fn fetch_first(&self, leader: &NodeId, data: &Path) -> Result<Value, String> {
        let (mut send, mut recv) = self.link.open_stream(leader, DB, json!({ "op": "pull", "snapshot": true, "seq": 0, "term": 0 })).await.map_err(|e| e.0)?;
        let _ = send.finish();
        let h = tokio::time::timeout(Duration::from_secs(60), link::read_head(&mut recv)).await.map_err(|_| "no answer in time".to_string())?.map_err(|e| e.0)?;
        if h["snapshot"].as_bool() != Some(true) {
            return Err(h["error"].as_str().unwrap_or("no snapshot").to_string());
        }
        std::fs::create_dir_all(data).map_err(|e| e.to_string())?;
        let (pos, files, key, cfg) = Self::read_snapshot(&mut recv, &h, &data.join("tmp").join("snap")).await?;
        if key.len() != 32 {
            return Err("the leader sent no key".into());
        }
        let kp = data.join("secret.key");
        let tmp = data.join(".secret.key.tmp");
        {
            use std::os::unix::fs::OpenOptionsExt;
            let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp).map_err(|e| e.to_string())?;
            std::io::Write::write_all(&mut f, &key).map_err(|e| e.to_string())?;
        }
        std::fs::rename(&tmp, &kp).map_err(|e| e.to_string())?;
        repl::install(data, &files, pos)?;
        repl::write_position(data, pos);
        let _ = std::fs::write(data.join("files-app.json"), serde_json::to_vec_pretty(&cfg).unwrap_or_default());
        tracing::info!("files service: the databases copied from {} (at {}/{})", self.label(leader), pos.0, pos.1);
        Ok(cfg)
    }

    async fn pull_loop(self: Arc<Self>) {
        let mut rx = self.role.subscribe();
        loop {
            if *rx.borrow() != Role::Replica {
                let _ = tokio::time::timeout(Duration::from_secs(2), rx.changed()).await;
                continue;
            }
            let (Some(app), Some(leader)) = (self.app(), self.st().leader.clone()) else {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            };
            if leader == self.me || !self.synced.load(Relaxed) {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
            if let Err(e) = self.pull_once(&app, &leader).await {
                tracing::debug!("files service: pulling from {}: {e}", self.label(&leader));
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }

    async fn pull_once(&self, app: &Arc<App>, leader: &NodeId) -> Result<(), String> {
        let pos = LOG.position();
        // a position read back after a start may be behind what the databases hold (or hold what
        // the leader never had): the first pull after a start takes them whole
        let snap = self.resync.load(Relaxed) || !LOG.exact();
        let head = json!({ "op": "pull", "seq": pos.0, "term": pos.1, "snapshot": snap, "wait_ms": PULL_WAIT.as_millis() as u64 });
        let (mut send, mut recv) = self.link.open_stream(leader, DB, head).await.map_err(|e| e.0)?;
        let _ = send.finish();
        let h = tokio::time::timeout(PULL_WAIT + Duration::from_secs(60), link::read_head(&mut recv)).await.map_err(|_| "no answer in time".to_string())?.map_err(|e| e.0)?;
        if let Some(e) = h["error"].as_str() {
            return Err(e.to_string());
        }
        if h["snapshot"].as_bool() == Some(true) {
            let (pos, files, _, _) = Self::read_snapshot(&mut recv, &h, &app.tmp_dir().join("snap")).await?;
            let a = app.clone();
            tokio::task::spawn_blocking(move || {
                // what this node had is kept once, in case it was wanted after all
                let keep = a.cfg.data.join("shelf.db.before-resync");
                let _ = std::fs::remove_file(&keep);
                let _ = a.db.raw().execute("VACUUM INTO ?1", [keep.display().to_string()]);
                repl::restore(&a, &files, pos)
            })
            .await
            .map_err(|e| e.to_string())??;
            self.resync.store(false, Relaxed);
            repl::write_position(&app.cfg.data, pos);
            let _ = app.pics.load(&app.db);
            self.pics_dirty.store(true, Relaxed);
            tracing::info!("files service: the leader's databases taken whole (at {}/{})", pos.0, pos.1);
            return Ok(());
        }
        let heads = h["entries"].as_array().cloned().unwrap_or_default();
        let mut entries = Vec::with_capacity(heads.len());
        for e in &heads {
            let len = e["len"].as_u64().unwrap_or(0) as usize;
            if len > 64 << 20 {
                return Err("an entry too big".into());
            }
            let mut cs = vec![0u8; len];
            recv.read_exact(&mut cs).await.map_err(|e| e.to_string())?;
            entries.push(Entry { seq: e["seq"].as_u64().unwrap_or(0), term: e["term"].as_u64().unwrap_or(0), db: e["db"].as_str().unwrap_or_default().to_string(), cs });
        }
        LOG.confirm();
        if entries.is_empty() {
            return Ok(());
        }
        let a = app.clone();
        let pics = entries.iter().any(|e| e.db == "shelf");
        tokio::task::spawn_blocking(move || {
            for e in entries {
                if let Err(err) = repl::apply_entry(&a, &e.db, &e.cs, false) {
                    tracing::warn!("files service: entry {} of {}: {err}", e.seq, e.db);
                }
                LOG.applied(e);
            }
        })
        .await
        .map_err(|e| e.to_string())?;
        if pics {
            // the pictures' index in memory follows the table (at most every few seconds)
            self.pics_dirty.store(true, Relaxed);
        }
        Ok(())
    }

    async fn push_loop(self: Arc<Self>) {
        let mut pics_at = Instant::now();
        loop {
            tokio::select! {
                _ = LOG.pending_note.notified() => {}
                _ = tokio::time::sleep(Duration::from_secs(2)) => {}
            }
            if self.pics_dirty.load(Relaxed) && pics_at.elapsed() > Duration::from_secs(5) {
                if let Some(app) = self.app() {
                    self.pics_dirty.store(false, Relaxed);
                    pics_at = Instant::now();
                    let _ = tokio::task::spawn_blocking(move || app.pics.load(&app.db)).await;
                }
            }
            if matches!(self.role(), Role::Leader | Role::Off | Role::Single) {
                let _ = LOG.take_pending();
                continue;
            }
            let Some(leader) = self.st().leader.clone().filter(|l| *l != self.me) else { continue };
            let items = LOG.take_pending();
            if items.is_empty() {
                continue;
            }
            let heads: Vec<Value> = items.iter().map(|(db, cs)| json!({ "db": db, "len": cs.len() })).collect();
            let r = async {
                let (mut send, mut recv) = self.link.open_stream(&leader, DB, json!({ "op": "push", "items": heads })).await.map_err(|e| e.0)?;
                for (_, cs) in &items {
                    send.write_all(cs).await.map_err(|e| e.to_string())?;
                }
                let _ = send.finish();
                let v = tokio::time::timeout(Duration::from_secs(30), link::read_head(&mut recv)).await.map_err(|_| "no answer".to_string())?.map_err(|e| e.0)?;
                if v["ok"].as_bool() == Some(true) { Ok(()) } else { Err(v["error"].as_str().unwrap_or("refused").to_string()) }
            }
            .await;
            if let Err(e) = r {
                tracing::debug!("files service: this node's changes to {}: {e}", self.label(&leader));
                LOG.unpend(items);
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        }
    }

    /// The wiki's pictures (`<data>/wiki/<page>/<name>`), copied from the leader every 30 s.
    async fn wiki_loop(self: Arc<Self>) {
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            if self.role() != Role::Replica || !self.synced.load(Relaxed) {
                continue;
            }
            let (Some(app), Some(leader)) = (self.app(), self.st().leader.clone()) else { continue };
            if let Err(e) = self.wiki_once(&app, &leader).await {
                tracing::debug!("files service: the wiki's pictures from {}: {e}", self.label(&leader));
            }
        }
    }

    async fn wiki_once(&self, app: &Arc<App>, leader: &NodeId) -> Result<(), String> {
        let v = self.ask(leader, DB, json!({ "op": "wiki-list" })).await?;
        let theirs: BTreeMap<String, (u64, i64)> = v["files"]
            .as_array()
            .map(|l| l.iter().filter_map(|x| Some((x[0].as_str()?.to_string(), (x[1].as_u64()?, x[2].as_i64()?)))).collect())
            .unwrap_or_default();
        let root = app.cfg.data.join("wiki");
        let ours: BTreeMap<String, (u64, i64)> = wiki_list(&root).into_iter().map(|(p, s, m)| (p, (s, m))).collect();
        for (p, meta) in &theirs {
            if ours.get(p) == Some(meta) || !p.split('/').all(crate::osada1::vfs::valid_name) || p.split('/').count() != 2 {
                continue;
            }
            let (mut send, mut recv) = self.link.open_stream(leader, DB, json!({ "op": "wiki-get", "path": p })).await.map_err(|e| e.0)?;
            let _ = send.finish();
            let h = link::read_head(&mut recv).await.map_err(|e| e.0)?;
            let Some(len) = h["len"].as_u64() else { continue };
            let mut b = vec![0u8; len as usize];
            recv.read_exact(&mut b).await.map_err(|e| e.to_string())?;
            let to = root.join(p);
            if let Some(d) = to.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let tmp = to.with_extension("part~");
            std::fs::write(&tmp, &b).map_err(|e| e.to_string())?;
            if let Ok(f) = std::fs::File::options().write(true).open(&tmp) {
                let _ = f.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(meta.1.max(0) as u64));
            }
            std::fs::rename(&tmp, &to).map_err(|e| e.to_string())?;
        }
        for p in ours.keys().filter(|p| !theirs.contains_key(*p)) {
            let _ = std::fs::remove_file(root.join(p));
        }
        Ok(())
    }

    // ---- homes on another node's disk ---------------------------------------------

    /// The backend of a home or group folder on another files node's disk (the drop-in's), when this
    /// node is not that one and the files service is spread; None: this node's disk.
    pub fn remote_disk(&self, app: &App, owner: &str) -> Option<Arc<dyn Backend>> {
        if matches!(self.role(), Role::Off | Role::Single) {
            return None;
        }
        let disk = crate::osada1::db::get_setting(&app.db, "files_disk").ok().flatten()?;
        if disk == self.me.0 {
            return None;
        }
        Some(Arc::new(Disk { link: self.link.clone(), node: NodeId(disk), owner: owner.to_string() }))
    }

    /// The `vfs` stream: a home or group folder on this node's disk, for the other files nodes.
    pub fn vfs_server(self: &Arc<Self>) -> StreamHandler {
        let s = self.clone();
        Arc::new(move |peer: NodeId, _kind: String, head: Value, mut send: quinn::SendStream, recv: quinn::RecvStream| {
            let s = s.clone();
            async move {
                let app = s.app();
                let (Some(app), true) = (app, s.may_files(&peer)) else {
                    let _ = link::write_head(&mut send, fs_err(&FsError::Remote("the files service does not run there".into()))).await;
                    let _ = send.finish();
                    return;
                };
                serve_vfs(&app, head, send, recv).await;
            }
            .boxed()
        })
    }

    // ---- at an edge ----------------------------------------------------------------

    /// Where a request goes, while there is more than one files node: writes and everything not on
    /// the read list to the leader, reads by the mode. None: home as ever (or nobody up: away).
    pub fn pick(&self, method: &Method, path: &str, headers: &HeaderMap, client: IpAddr) -> Option<Pick> {
        // signing in and changing credentials: at a node that keeps the secrets (Round 29), which
        // the files leader (or home) in a private network need not be
        if auth_path(path) {
            let p = self.placement();
            let to = p.home_node().filter(|h| self.holds_secrets(&p, h)).or_else(|| self.secret_holder(&p));
            if let Some(node) = to.filter(|n| *n != self.me) {
                return Some(Pick { node, min_seq: None, key: client_key(headers, client), busy: None, from_leader: None });
            }
        }
        let (fnodes, mode) = self.seen();
        if fnodes.len() <= 1 {
            return None;
        }
        let st = self.st();
        let leader = st.leader.clone().filter(|l| st.peers.get(l).is_some_and(|x| x.up));
        let read = is_read(method) && read_ok(path);
        let key = client_key(headers, client);
        let candidates: Vec<NodeId> = if read && mode != SpreadMode::Failover {
            fnodes
                .iter()
                .filter(|n| **n != self.me)
                .filter(|n| st.peers.get(*n).is_some_and(|x| x.up && x.report.as_ref().is_some_and(|r| r.synced && (r.role == "leader" || r.role == "replica"))))
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let node = if candidates.is_empty() {
            leader.clone()?
        } else {
            match mode {
                SpreadMode::RoundRobin => candidates[self.rr.fetch_add(1, Relaxed) % candidates.len()].clone(),
                SpreadMode::Nearest => candidates.iter().min_by(|a, b| st.peers[*a].rtt_ms.total_cmp(&st.peers[*b].rtt_ms)).cloned()?,
                SpreadMode::LeastBusy => candidates.iter().min_by_key(|n| (st.peers[*n].inflight.load(Relaxed), self.rr.fetch_add(1, Relaxed) % 7)).cloned()?,
                SpreadMode::Failover => leader.clone()?,
            }
        };
        let min_seq = if Some(&node) != leader.as_ref() {
            let c = self.clients.lock().unwrap_or_else(|e| e.into_inner());
            c.get(&key).filter(|(_, t)| t.elapsed() < Duration::from_secs(60)).map(|(s, _)| *s)
        } else {
            None
        };
        let busy = st.peers.get(&node).map(|x| x.inflight.clone()).unwrap_or_default();
        busy.fetch_add(1, Relaxed);
        Some(Pick { node, min_seq, key, busy: Some(busy), from_leader: leader })
    }

    /// The answer's head came: the client's last write, when the leader said it.
    pub fn answered(&self, pick: &mut Pick, headers: &HeaderMap) {
        if let Some(b) = pick.busy.take() {
            b.fetch_sub(1, Relaxed);
        }
        let seq = headers.get("x-osada-seq").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
        if let (Some(seq), true) = (seq, pick.from_leader.as_ref() == Some(&pick.node)) {
            let mut c = self.clients.lock().unwrap_or_else(|e| e.into_inner());
            if c.len() > 20_000 {
                c.retain(|_, (_, t)| t.elapsed() < Duration::from_secs(60));
            }
            c.insert(pick.key, (seq, Instant::now()));
        }
    }

    /// Admin → files: where the files service runs, how it is doing on each node.
    pub fn status(&self) -> Value {
        let p = self.placement();
        let fnodes = p.files_nodes();
        let me_rep = self.report();
        let st = self.st();
        let lead_seq = if self.role() == Role::Leader { me_rep.seq } else { st.leader.as_ref().and_then(|l| st.peers.get(l)).and_then(|x| x.report.as_ref()).map_or(0, |r| r.seq) };
        let nodes: Vec<Value> = fnodes
            .iter()
            .map(|n| {
                let (rep, up, rtt) = if *n == self.me { (Some(me_rep.clone()), true, 0.0) } else { st.peers.get(n).map_or((None, false, 0.0), |x| (x.report.clone(), x.up, x.rtt_ms)) };
                json!({
                    "node": n.0, "name": p.node_label(n), "up": up, "rtt_ms": (rtt * 10.0).round() / 10.0,
                    "role": rep.as_ref().map(|r| r.role.clone()), "term": rep.as_ref().map(|r| r.term),
                    "seq": rep.as_ref().map(|r| r.seq), "lag": rep.as_ref().map(|r| lead_seq.saturating_sub(r.seq)),
                    "served": rep.as_ref().map(|r| r.served), "synced": rep.as_ref().map(|r| r.synced),
                    "acked": st.acks.get(n).map(|a| a.0),
                })
            })
            .collect();
        json!({
            "settings": p.files_service, "home": p.home_node().map(|h| h.0),
            "spread": fnodes.len() > 1, "me": self.me.0, "role": self.role().name(), "term": st.term,
            "leader": st.leader.as_ref().map(|l| l.0.clone()), "handover": st.handover.as_ref().map(|l| l.0.clone()),
            "nodes": nodes, "disk": self.app().and_then(|a| crate::osada1::db::get_setting(&a.db, "files_disk").ok().flatten()),
            "at": now_ms(),
        })
    }
}

/// Where an edge sends a request, and what it waits for.
pub struct Pick {
    pub node: NodeId,
    /// the client's last write: a replica answers once it has it
    pub min_seq: Option<u64>,
    key: u64,
    busy: Option<Arc<AtomicUsize>>,
    from_leader: Option<NodeId>,
}

impl Drop for Pick {
    fn drop(&mut self) {
        if let Some(b) = self.busy.take() {
            b.fetch_sub(1, Relaxed);
        }
    }
}

fn client_key(h: &HeaderMap, client: IpAddr) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut s = std::collections::hash_map::DefaultHasher::new();
    match crate::osada1::auth::cookie_token(h).or_else(|| h.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).map(str::to_string)) {
        Some(t) => t.hash(&mut s),
        None => client.hash(&mut s),
    }
    s.finish()
}

fn is_read(m: &Method) -> bool {
    matches!(*m, Method::GET | Method::HEAD)
}

/// The reads any files node answers (the rest goes to the leader).
/// The requests that sign in, sign out or change credentials: answered by a node that keeps the
/// secrets of the accounts (Round 29), not by the files leader as such.
pub fn auth_path(path: &str) -> bool {
    matches!(
        path,
        "/api/signin" | "/api/signin/totp" | "/api/signin/fido2" | "/api/signout" | "/api/login" | "/api/logout" | "/api/account/password" | "/api/account/end-session"
            | "/api/admin/users/reset-totp" | "/api/admin/users/reset-fido2" | "/api/admin/users/end-session"
    ) || path.starts_with("/api/account/totp/")
        || path.starts_with("/api/account/fido2/")
}

pub fn read_ok(path: &str) -> bool {
    const PREFIXES: [&str; 11] = ["/craft/", "/api/ls/", "/api/raw/", "/api/thumb/", "/api/du/", "/api/space/", "/api/v1/list", "/api/v1/file/", "/api/sync/ls/", "/s/", "/static/"];
    PREFIXES.iter().any(|p| path.starts_with(p)) || path == "/api/pictures"
}

fn wiki_list(root: &Path) -> Vec<(String, u64, i64)> {
    let mut out = Vec::new();
    for d in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let page = d.file_name().to_string_lossy().into_owned();
        for f in std::fs::read_dir(d.path()).into_iter().flatten().flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            if name.ends_with(".part~") {
                continue;
            }
            if let Ok(m) = f.metadata().filter(|m| m.is_file()) {
                let mtime = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
                out.push((format!("{page}/{name}"), m.len(), mtime));
            }
        }
    }
    out
}

trait FilterOk: Sized {
    fn filter(self, f: impl FnOnce(&std::fs::Metadata) -> bool) -> Result<std::fs::Metadata, io::Error>;
}
impl FilterOk for Result<std::fs::Metadata, io::Error> {
    fn filter(self, f: impl FnOnce(&std::fs::Metadata) -> bool) -> Result<std::fs::Metadata, io::Error> {
        match self {
            Ok(m) if f(&m) => Ok(m),
            Ok(_) => Err(io::Error::other("not a file")),
            Err(e) => Err(e),
        }
    }
}

// ---- the middleware of the files service's router -----------------------------------

fn tag(r: &mut Response, s: &Spread) {
    if let Ok(v) = HeaderValue::from_str(&s.me.0) {
        r.headers_mut().insert("x-osada-node", v);
    }
}

/// On every request to the files service: the leader answers writes and says how far it is (and
/// waits up to 2 s for a replica to have a write); a replica answers reads (after the client's last
/// write) and passes the rest to the leader.
pub async fn layer(State(app): State<Arc<App>>, req: Request, next: Next) -> Response {
    let Some(s) = app.spread.clone() else { return next.run(req).await };
    s.served.fetch_add(1, Relaxed);
    let role = s.role();
    if matches!(role, Role::Off | Role::Single) {
        // one files node: as ever
        return next.run(req).await;
    }
    let mutating = !matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS) && req.method().as_str() != "PROPFIND";
    s.prefetch_session(req.headers()).await;
    // credentials: here when this node keeps the secrets, else at one that does (Round 29)
    if auth_path(req.uri().path()) {
        if s.node.keeps_any_secrets() {
            let mut r = next.run(req).await;
            tag(&mut r, &s);
            return r;
        }
        if let Some(to) = s.secret_holder(&s.placement()) {
            let client = req.extensions().get::<crate::osada1::edge::Remote>().map(|r| r.0).unwrap_or(IpAddr::from([127, 0, 0, 1]));
            let mut r = crate::relay::forward(&s.link, &to, req, client).await;
            if let Ok(v) = HeaderValue::from_str(&s.me.0) {
                r.headers_mut().insert("x-osada-via", v);
            }
            return r;
        }
    }
    if role == Role::Leader {
        let mut r = next.run(req).await;
        let seq = LOG.position().0;
        if mutating && seq > LOG.acked() && s.st().acks.values().any(|a| a.1.elapsed() < Duration::from_secs(30)) {
            LOG.wait_acked(seq, SEMI_SYNC).await;
        }
        if let Ok(v) = HeaderValue::from_str(&seq.to_string()) {
            r.headers_mut().insert("x-osada-seq", v);
        }
        tag(&mut r, &s);
        return r;
    }
    let path = req.uri().path().to_string();
    if mutating || !read_ok(&path) {
        let leader = s.st().leader.clone().filter(|l| *l != s.me);
        let Some(leader) = leader.filter(|_| role == Role::Replica) else {
            let msg = if s.st().handover.is_some() { "the files service is moving to another node: again in a moment" } else { "the files service has no leader right now: again in a moment" };
            return (StatusCode::SERVICE_UNAVAILABLE, [(header::RETRY_AFTER, "5")], axum::Json(json!({ "error": msg }))).into_response();
        };
        let client = req.extensions().get::<crate::osada1::edge::Remote>().map(|r| r.0).unwrap_or(IpAddr::from([127, 0, 0, 1]));
        // the leader's answer says it answered; this node passed it on
        let mut r = crate::relay::forward(&s.link, &leader, req, client).await;
        if let Ok(v) = HeaderValue::from_str(&s.me.0) {
            r.headers_mut().insert("x-osada-via", v);
        }
        return r;
    }
    if let Some(min) = req.headers().get("x-osada-min-seq").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok()) {
        LOG.wait_seq(min, READ_WAIT).await;
    }
    let mut r = next.run(req).await;
    tag(&mut r, &s);
    r
}

/// Background work of the files service (backups, scans, the users table…): only while this node
/// leads it (or is its only node); stopped when it no longer does.
pub fn spawn_leading<F, Fut>(app: &Arc<App>, what: &'static str, f: F)
where
    F: Fn(Arc<App>) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let Some(s) = app.spread.clone() else {
        tokio::spawn(f(app.clone()));
        return;
    };
    let app = app.clone();
    tokio::spawn(async move {
        let mut rx = s.role.subscribe();
        loop {
            let _ = rx.wait_for(|r| matches!(r, Role::Leader | Role::Single)).await;
            let job = tokio::spawn(f(app.clone()));
            let _ = rx.wait_for(|r| !matches!(r, Role::Leader | Role::Single)).await;
            job.abort();
            tracing::debug!("files service: {what} stopped (not the leader)");
        }
    });
}

/// Whether this App leads its files service (or is its only node).
pub fn leads(app: &App) -> bool {
    app.spread.as_ref().is_none_or(|s| matches!(s.role(), Role::Leader | Role::Single | Role::Off))
}

// ---- homes on another node's disk: the stream and the backend --------------------------

fn fs_err(e: &FsError) -> Value {
    let (k, m) = match e {
        FsError::NotFound => ("notfound", String::new()),
        FsError::Exists => ("exists", String::new()),
        FsError::NotDir => ("notdir", String::new()),
        FsError::IsDir => ("isdir", String::new()),
        FsError::Denied => ("denied", String::new()),
        FsError::Invalid(m) => ("invalid", m.clone()),
        FsError::Io(m) => ("io", m.clone()),
        FsError::Remote(m) => ("remote", m.clone()),
    };
    json!({ "ok": false, "err": k, "msg": m })
}

fn err_of(v: &Value) -> FsError {
    let m = v["msg"].as_str().unwrap_or_default().to_string();
    match v["err"].as_str().unwrap_or_default() {
        "notfound" => FsError::NotFound,
        "exists" => FsError::Exists,
        "notdir" => FsError::NotDir,
        "isdir" => FsError::IsDir,
        "denied" => FsError::Denied,
        "invalid" => FsError::Invalid(m),
        "io" => FsError::Io(m),
        _ => FsError::Remote(if m.is_empty() { v["error"].as_str().unwrap_or("the node with the files did not answer").to_string() } else { m }),
    }
}

fn entry_json(e: &FsEntry) -> Value {
    json!({ "name": e.name, "dir": e.is_dir, "size": e.size, "mtime": e.mtime, "nanos": e.nanos })
}

fn entry_of(v: &Value) -> FsEntry {
    FsEntry {
        name: v["name"].as_str().unwrap_or_default().to_string(),
        is_dir: v["dir"].as_bool().unwrap_or(false),
        size: v["size"].as_u64().unwrap_or(0),
        mtime: v["mtime"].as_i64().unwrap_or(0),
        nanos: v["nanos"].as_u64().unwrap_or(0) as u32,
    }
}

async fn serve_vfs(app: &Arc<App>, head: Value, mut send: quinn::SendStream, recv: quinn::RecvStream) {
    let owner = head["owner"].as_str().unwrap_or_default();
    let b = match crate::osada1::stores::local_backend(app, owner) {
        Ok(b) => b,
        Err(e) => {
            let _ = link::write_head(&mut send, fs_err(&FsError::Invalid(e.msg))).await;
            let _ = send.finish();
            return;
        }
    };
    let path = |k: &str| RelPath::parse(head[k].as_str().unwrap_or_default());
    let answer: Result<Value, FsError> = async {
        let p = path("path")?;
        Ok(match head["op"].as_str().unwrap_or_default() {
            "stat" => json!({ "ok": true, "entry": entry_json(&b.stat(&p).await?) }),
            "list" => json!({ "ok": true, "entries": b.list(&p).await?.iter().map(entry_json).collect::<Vec<_>>() }),
            "open" => {
                use tokio::io::AsyncSeekExt;
                let (e, mut r) = b.open(&p).await?;
                let from = head["from"].as_u64().unwrap_or(0).min(e.size);
                r.seek(std::io::SeekFrom::Start(from)).await.map_err(FsError::from)?;
                if link::write_head(&mut send, json!({ "ok": true, "entry": entry_json(&e) })).await.is_err() {
                    return Ok(Value::Null);
                }
                let _ = tokio::io::copy(&mut r, &mut send).await;
                let _ = send.finish();
                return Ok(Value::Null);
            }
            "write" => {
                let body: ByteStream = Box::pin(tokio_util::io::ReaderStream::with_capacity(recv, 256 << 10));
                json!({ "ok": true, "entry": entry_json(&b.write(&p, body).await?) })
            }
            "mkdir" => {
                b.mkdir(&p).await?;
                json!({ "ok": true })
            }
            "remove" => {
                b.remove(&p).await?;
                json!({ "ok": true })
            }
            "rename" => {
                b.rename(&p, &path("to")?).await?;
                json!({ "ok": true })
            }
            "space" => json!({ "ok": true, "space": b.space(&p).await?.map(|s| json!({ "size": s.size, "used": s.used, "free": s.free })) }),
            "mtime" => {
                b.set_mtime(&p, head["mtime"].as_i64().unwrap_or(0)).await?;
                json!({ "ok": true })
            }
            "du" => json!({ "ok": true, "n": b.du(&p).await? }),
            _ => return Err(FsError::Invalid("no such op".into())),
        })
    }
    .await;
    match answer {
        Ok(Value::Null) => {}
        Ok(v) => {
            let _ = link::write_head(&mut send, v).await;
            let _ = send.finish();
        }
        Err(e) => {
            let _ = link::write_head(&mut send, fs_err(&e)).await;
            let _ = send.finish();
        }
    }
}

/// A home or group folder on another node's disk.
pub struct Disk {
    link: Arc<Link>,
    node: NodeId,
    owner: String,
}

impl Disk {
    async fn call(&self, mut head: Value, body: Option<ByteStream>) -> Result<(Value, quinn::RecvStream), FsError> {
        head["owner"] = json!(self.owner);
        let (mut send, mut recv) = self.link.open_stream(&self.node, VFS, head).await.map_err(|e| FsError::Remote(format!("the node with these files: {}", e.0)))?;
        match body {
            Some(mut b) => {
                while let Some(chunk) = b.next().await {
                    let chunk = chunk.map_err(FsError::from)?;
                    send.write_all(&chunk).await.map_err(|e| FsError::Remote(e.to_string()))?;
                }
                let _ = send.finish();
            }
            None => {
                let _ = send.finish();
            }
        }
        let v = link::read_head(&mut recv).await.map_err(|e| FsError::Remote(e.0))?;
        if v["ok"].as_bool() != Some(true) {
            return Err(err_of(&v));
        }
        Ok((v, recv))
    }
    async fn op(&self, head: Value) -> Result<Value, FsError> {
        self.call(head, None).await.map(|(v, _)| v)
    }
}

#[async_trait]
impl Backend for Disk {
    async fn stat(&self, p: &RelPath) -> Result<FsEntry, FsError> {
        Ok(entry_of(&self.op(json!({ "op": "stat", "path": p.to_string() })).await?["entry"]))
    }
    async fn list(&self, p: &RelPath) -> Result<Vec<FsEntry>, FsError> {
        let v = self.op(json!({ "op": "list", "path": p.to_string() })).await?;
        Ok(v["entries"].as_array().map(|l| l.iter().map(entry_of).collect()).unwrap_or_default())
    }
    async fn open(&self, p: &RelPath) -> Result<(FsEntry, Box<dyn ReadSeek>), FsError> {
        let (v, recv) = self.call(json!({ "op": "open", "path": p.to_string(), "from": 0 }), None).await?;
        let e = entry_of(&v["entry"]);
        let r = RemoteReader { link: self.link.clone(), node: self.node.clone(), owner: self.owner.clone(), path: p.to_string(), size: e.size, pos: 0, stream: Some(recv), opening: None, seek_to: None };
        Ok((e, Box::new(r)))
    }
    async fn write(&self, p: &RelPath, data: ByteStream) -> Result<FsEntry, FsError> {
        Ok(entry_of(&self.call(json!({ "op": "write", "path": p.to_string() }), Some(data)).await?.0["entry"]))
    }
    async fn mkdir(&self, p: &RelPath) -> Result<(), FsError> {
        self.op(json!({ "op": "mkdir", "path": p.to_string() })).await.map(|_| ())
    }
    async fn remove(&self, p: &RelPath) -> Result<(), FsError> {
        self.op(json!({ "op": "remove", "path": p.to_string() })).await.map(|_| ())
    }
    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<(), FsError> {
        self.op(json!({ "op": "rename", "path": from.to_string(), "to": to.to_string() })).await.map(|_| ())
    }
    async fn space(&self, p: &RelPath) -> Result<Option<Space>, FsError> {
        let v = self.op(json!({ "op": "space", "path": p.to_string() })).await?;
        Ok(v["space"].as_object().map(|s| Space { size: s["size"].as_u64().unwrap_or(0), used: s["used"].as_u64().unwrap_or(0), free: s["free"].as_u64().unwrap_or(0) }))
    }
    async fn set_mtime(&self, p: &RelPath, mtime: i64) -> Result<(), FsError> {
        self.op(json!({ "op": "mtime", "path": p.to_string(), "mtime": mtime })).await.map(|_| ())
    }
    async fn du(&self, p: &RelPath) -> Result<u64, FsError> {
        Ok(self.op(json!({ "op": "du", "path": p.to_string() })).await?["n"].as_u64().unwrap_or(0))
    }
}

/// A file on another node's disk, read as it is asked for: one stream from where it is read,
/// another after a seek.
struct RemoteReader {
    link: Arc<Link>,
    node: NodeId,
    owner: String,
    path: String,
    size: u64,
    pos: u64,
    stream: Option<quinn::RecvStream>,
    opening: Option<BoxFuture<'static, io::Result<quinn::RecvStream>>>,
    seek_to: Option<u64>,
}

impl AsyncRead for RemoteReader {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let me = &mut *self;
        if me.pos >= me.size {
            return Poll::Ready(Ok(()));
        }
        if me.stream.is_none() {
            if me.opening.is_none() {
                let (link, node, owner, path, from) = (me.link.clone(), me.node.clone(), me.owner.clone(), me.path.clone(), me.pos);
                me.opening = Some(
                    async move {
                        let head = json!({ "op": "open", "owner": owner, "path": path, "from": from });
                        let (mut send, mut recv) = link.open_stream(&node, VFS, head).await.map_err(|e| io::Error::other(e.0))?;
                        let _ = send.finish();
                        let v = link::read_head(&mut recv).await.map_err(|e| io::Error::other(e.0))?;
                        if v["ok"].as_bool() != Some(true) {
                            return Err(io::Error::other(err_of(&v).to_string()));
                        }
                        Ok(recv)
                    }
                    .boxed(),
                );
            }
            match me.opening.as_mut().map(|f| f.as_mut().poll(cx)) {
                Some(Poll::Ready(Ok(s))) => {
                    me.opening = None;
                    me.stream = Some(s);
                }
                Some(Poll::Ready(Err(e))) => {
                    me.opening = None;
                    return Poll::Ready(Err(e));
                }
                _ => return Poll::Pending,
            }
        }
        let before = buf.filled().len();
        let Some(s) = me.stream.as_mut() else { return Poll::Pending };
        match Pin::new(s).poll_read(cx, buf) {
            Poll::Ready(Ok(())) => {
                me.pos += (buf.filled().len() - before) as u64;
                Poll::Ready(Ok(()))
            }
            other => other,
        }
    }
}

impl AsyncSeek for RemoteReader {
    fn start_seek(mut self: Pin<&mut Self>, pos: std::io::SeekFrom) -> io::Result<()> {
        let to = match pos {
            std::io::SeekFrom::Start(n) => n as i128,
            std::io::SeekFrom::End(n) => self.size as i128 + n as i128,
            std::io::SeekFrom::Current(n) => self.pos as i128 + n as i128,
        };
        if to < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "before the start"));
        }
        self.seek_to = Some(to as u64);
        Ok(())
    }
    fn poll_complete(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<u64>> {
        if let Some(to) = self.seek_to.take() {
            if to != self.pos {
                self.stream = None;
                self.opening = None;
                self.pos = to;
            }
        }
        Poll::Ready(Ok(self.pos))
    }
}
