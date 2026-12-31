//! The client of an osada room (osada's src/osada1/rooms.rs says what a room is): what an app's
//! open document and the room tell each other, saving, being offline, the file changed by somebody
//! else. It does no input or output of its own: the host (osada's page around the browser's app,
//! osada's desktop program next to a native one) carries its requests out and passes it the answers
//! and the room's events, so the same thing runs, and is tested, everywhere.

use std::collections::{BTreeMap, HashMap, VecDeque};

use base64::Engine as _;
use loro::{LoroDoc, VersionVector};
use serde_json::{json, Value};

use crate::comments::{Done, Op};
use crate::live::{Live, Model, Other};
use crate::shared::Shared;

/// What the host tells.
#[derive(Clone, Debug)]
pub enum In {
    /// One of the room's events (`room` of the event stream).
    Event(Value),
    /// A request's answer; status 0: it did not get there (or its answer not back).
    Http { id: u32, status: u16, etag: Option<String>, body: Vec<u8> },
    /// The event stream is there (again), with this editing, or it isn't.
    Online(Option<String>),
    /// The person wants it saved now.
    Save,
    /// Comments that waited for somebody to have the document open.
    Comments(Vec<Op>),
}

/// What the host shall do.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    Http { id: u32, method: &'static str, path: String, headers: Vec<(&'static str, String)>, body: Vec<u8> },
    /// What to show about the document now.
    Say(Value),
    /// Keep this for when there is no connection or the program ends (none: nothing to keep).
    Keep(Option<Vec<u8>>),
    /// What became of `In::Comments`: they are in the document (not in the file yet).
    Commented(Vec<Done>),
}

pub struct Cfg {
    pub loc: String,
    pub path: String,
    /// The file's name, which says its format (a file that is itself what is shared has the path /).
    pub name: String,
    /// The editing (osada's edits.rs) it is; none while there is no connection.
    pub edit: Option<String>,
    /// What was kept the last time (`Out::Keep`).
    pub kept: Option<Vec<u8>>,
    /// A copy of the file and its version, to begin with when there is no connection.
    pub file: Option<(String, Vec<u8>)>,
    /// Whether others get at the file too, as far as is known without a connection.
    pub shared: bool,
    /// A random number.
    pub seed: u64,
}

/// The set of apps this one is of (deploy/craft/craft.lock's PIN): a file is read the same by
/// everybody in a room only if they are of one set.
const SET: u32 = match option_env!("CRAFT_PIN") {
    Some(p) => {
        let (b, mut i, mut n) = (p.as_bytes(), 0, 0);
        while i < b.len() {
            n = n * 10 + (b[i] - b'0') as u32;
            i += 1;
        }
        n
    }
    None => 0,
};

const PUSH_MS: u64 = 120;
const AT_MS: u64 = 250;
/// Saved when nothing changed for this long, or it is unsaved for that long.
const IDLE_MS: u64 = 2_500;
const UNSAVED_MS: u64 = 20_000;
/// A shared document without a connection can be changed this long: a moment's gap is none.
const GRACE_MS: u64 = 20_000;
const KEEP_MS: u64 = 4_000;
/// A gap in the updates is asked for when it is this old.
const GAP_MS: u64 = 1_500;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Phase {
    /// Not in a room (yet, or again); a document may be open all the same.
    Out,
    /// Its answer is waited for.
    Joining,
    /// In it, the file or the updates are on their way.
    Loading,
    Live,
    /// Looking at the file only: somebody has it locked, or has another version of the app.
    Looking,
    Ended,
}

enum Req {
    Join,
    Base,
    Log,
    Seed,
    Push(VersionVector),
    BlobGet(String),
    BlobPut(String),
    At,
    Save(u64),
    Outside(String),
    Merged(Vec<u8>, String),
    Snapshot,
    Look,
}

/// An update of the room.
struct Had {
    seq: u64,
    /// Everything up to it.
    all: VersionVector,
    /// What it brought.
    own: VersionVector,
}

/// Coming into a room: what came of what it needs.
#[derive(Default)]
struct Entry {
    seed: bool,
    base: Option<Vec<u8>>,
    log: Option<Vec<(u64, Vec<u8>)>>,
    /// What of the room is in the file, while the document here may still be another room's.
    saved: u64,
    etag: String,
    /// What of the document here was in the last room when that ended, so in the file.
    had: VersionVector,
}

pub struct Room<M: Model> {
    cfg: Cfg,
    phase: Phase,
    live: Option<Live<M>>,
    out: VecDeque<Out>,
    reqs: HashMap<u32, Req>,
    next: u32,
    rng: u64,
    now: u64,

    id: String,
    slot: u32,
    /// The room the document here is of, and who this was in it: another than the one it is coming
    /// into after a time without a connection.
    of: (String, u32),
    /// The file the document was made of, as the app opened it.
    base: Vec<u8>,
    /// The room's beginning as made here, until the room has it.
    seeding: Option<Vec<u8>>,
    entry: Entry,
    /// The room's last update this has, and those after a gap.
    seq: u64,
    ahead: BTreeMap<u64, Option<Vec<u8>>>,
    /// What this client's own among them bring (they come back empty).
    mine: BTreeMap<u64, VersionVector>,
    gap_since: Option<u64>,
    /// The number the room's state says it is at: a higher one than this has is a gap as well.
    top: u64,
    /// The file is in the app to be looked at only.
    looks: bool,
    /// Which of the room's states this is of, and what came while the room was asked to let this in.
    state_n: u64,
    early: Vec<Value>,
    /// Everything the room has, as of each number: what a save had in it.
    vv: VersionVector,
    vvs: Vec<Had>,
    /// The updates that were the file changed by somebody else, since the last save: what the room
    /// last wrote and these are what the file is.
    taken: Vec<u64>,
    /// Come back from what was kept: the numbers before are not known one by one.
    coarse: bool,
    pushing: Option<Vec<u8>>,
    /// Pushes whose answers did not come, with their numbers: a room that is gone says which it had
    /// last of `key`'s, so what of them is in the file.
    unsure: Vec<(u64, VersionVector)>,
    /// This document here, over all connections and rooms.
    key: String,
    pushes: u64,
    pushed_at: u64,

    write: bool,
    shared: bool,
    checkout: bool,
    lock: Option<Value>,
    saver: Option<u32>,
    saved: u64,
    etag: String,
    outside: Option<String>,
    /// Versions the room's states have told of, the last ones; and one an answer told of that no
    /// state has yet: the states until then are older than what is known.
    told: VecDeque<String>,
    ahead_of: Option<String>,
    compact: bool,
    members: BTreeMap<u32, (String, Value)>,

    want_save: bool,
    saving: bool,
    save_after: u64,
    save_cost: u64,
    changed_at: u64,
    unsaved_since: Option<u64>,

    offline_since: Option<u64>,
    retry_at: u64,
    retries: u32,
    placed: Value,
    placed_at: u64,
    blobs_out: VecDeque<(String, std::sync::Arc<Vec<u8>>)>,
    blobs_wait: HashMap<String, u64>,
    kept_at: u64,
    kept_len: u64,
    keep_soon: bool,
    keep_due: bool,
    kept: bool,
    rev: Option<u64>,
    looked_at: u64,
    said: Value,
    error: Option<String>,
}

fn b64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
}
fn un64(s: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(s).ok()
}
fn u32_at(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize)
}

/// A name in a URL's path.
fn enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

/// The room's list as osada sends it: number, slot, length, update.
fn read_log(b: &[u8]) -> Vec<(u64, Vec<u8>)> {
    let mut out = Vec::new();
    let mut i = 0;
    while let (Some(s), Some(n)) = (b.get(i..i + 8), u32_at(b, i + 12)) {
        let Some(u) = b.get(i + 16..i + 16 + n) else { break };
        out.push((u64::from_le_bytes(s.try_into().unwrap_or_default()), u.to_vec()));
        i += 16 + n;
    }
    out
}

impl<M: Model> Room<M> {
    pub fn new(cfg: Cfg) -> Room<M> {
        let rng = cfg.seed | 1;
        Room {
            phase: Phase::Out,
            live: None,
            out: VecDeque::new(),
            reqs: HashMap::new(),
            next: 0,
            rng,
            now: 0,
            id: String::new(),
            slot: 0,
            of: Default::default(),
            base: Vec::new(),
            seeding: None,
            entry: Entry::default(),
            seq: 0,
            ahead: BTreeMap::new(),
            mine: BTreeMap::new(),
            gap_since: None,
            top: 0,
            looks: false,
            state_n: 0,
            early: Vec::new(),
            vv: VersionVector::default(),
            vvs: Vec::new(),
            taken: Vec::new(),
            coarse: false,
            pushing: None,
            unsure: Vec::new(),
            key: format!("{rng:016x}"),
            pushes: 0,
            pushed_at: 0,
            write: true,
            shared: cfg.shared,
            checkout: false,
            lock: None,
            saver: None,
            saved: 0,
            etag: String::new(),
            outside: None,
            told: VecDeque::new(),
            ahead_of: None,
            compact: false,
            members: BTreeMap::new(),
            want_save: false,
            saving: false,
            save_after: 0,
            save_cost: 0,
            changed_at: 0,
            unsaved_since: None,
            offline_since: None,
            retry_at: 0,
            retries: 0,
            placed: Value::Null,
            placed_at: 0,
            blobs_out: VecDeque::new(),
            blobs_wait: HashMap::new(),
            kept_at: 0,
            kept_len: 0,
            keep_soon: false,
            keep_due: false,
            kept: false,
            rev: None,
            looked_at: 0,
            said: Value::Null,
            error: None,
            cfg,
        }
    }

    fn peer(&mut self) -> u64 {
        // (xorshift: any number nobody else has will do)
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng >> 1
    }

    // ---- what it says -------------------------------------------------------------------------

    /// The document is in the app.
    pub fn open(&self) -> bool {
        self.live.is_some() || self.looks
    }
    pub fn model(&self) -> Option<&M> {
        self.live.as_ref().map(|l| &l.model)
    }
    pub fn model_mut(&mut self) -> Option<(&mut M, &Shared)> {
        self.live.as_mut().map(|l| (&mut l.model, &l.sh))
    }
    /// In its room with nothing under way: it need not be looked at often.
    pub fn at_rest(&self) -> bool {
        self.phase == Phase::Live && self.offline_since.is_none() && self.reqs.is_empty() && self.gap_since.is_none()
    }
    /// Changes are let through.
    pub fn writable(&self) -> bool {
        self.write
            && self.live.is_some()
            && self.lock.is_none()
            && !matches!(self.phase, Phase::Ended | Phase::Looking)
            && (self.phase == Phase::Live && self.offline_since.is_none() || self.alone() || self.offline_since.is_some_and(|t| self.now < t + GRACE_MS))
    }
    /// It goes on without a connection: nobody else writes the file, or it is checked out.
    fn alone(&self) -> bool {
        !self.shared || self.checkout
    }
    /// Something is not in the file.
    pub fn unsaved(&self) -> bool {
        self.live.is_some() && (self.seq > self.saved || self.pending())
    }
    /// Where the document is nobody else's, all of it is in what was given to keep.
    pub fn kept_all(&self) -> bool {
        self.live.is_none() || self.alone() && !self.keep_due
    }
    /// It is given to keep in the next frame, not some seconds later.
    pub fn keep_now(&mut self) {
        self.keep_soon = true;
        self.keep_due |= self.unsaved();
    }
    /// The app closed the document, and something of it is not in the file: it goes on in `app`,
    /// one that nobody sees.
    pub fn aside(&mut self, app: &mut M::App) -> bool {
        let peer = self.peer();
        let Some(l) = &self.live else { return false };
        let (slot, sent, Ok(snap)) = (l.sh.slot, l.sh.sent_vv(), l.sh.snapshot()) else { return false };
        if M::open(app, &self.cfg.name, &self.base).is_err() {
            return false;
        }
        let Ok(mut l) = Live::<M>::attach(slot, peer, app, &[snap]) else { return false };
        l.sh.sent_is(sent);
        self.live = Some(l);
        self.rev = None;
        true
    }
    /// Something is not with osada.
    pub fn pending(&self) -> bool {
        self.pushing.is_some() || self.live.as_ref().is_some_and(|l| l.sh.pending())
    }

    fn say(&mut self) {
        let phase = match self.phase {
            _ if self.error.is_some() => "error",
            Phase::Ended => "gone",
            _ if self.looks && self.live.is_none() => "looking",
            _ if self.live.is_none() => "opening",
            // (in its room, and the document on its way there: that is no missing connection)
            Phase::Loading if self.offline_since.is_none() => "opening",
            _ if self.offline_since.is_some() || self.phase != Phase::Live => "offline",
            Phase::Live => "live",
            _ => "opening",
        };
        let v = json!({
            "phase": phase, "write": self.writable(), "unsaved": self.unsaved(), "pending": self.pending(), "kept": self.kept_all(), "saving": self.saving, "shared": self.shared, "checkout": self.checkout,
            "lock": self.lock, "error": self.error, "etag": self.etag,
            "others": self.members.iter().filter(|(s, _)| **s != self.slot).map(|(s, m)| json!({ "slot": s, "user": m.0 })).collect::<Vec<_>>(),
        });
        if v != self.said {
            self.said = v.clone();
            self.out.push_back(Out::Say(v));
        }
    }

    pub fn take_out(&mut self) -> Vec<Out> {
        self.out.drain(..).collect()
    }

    // ---- requests -------------------------------------------------------------------------------

    fn ask(&mut self, r: Req, method: &'static str, path: String, headers: Vec<(&'static str, String)>, body: Vec<u8>) {
        self.next += 1;
        self.reqs.insert(self.next, r);
        self.out.push_back(Out::Http { id: self.next, method, path, headers, body });
    }
    fn ask_json(&mut self, r: Req, path: &str, v: Value) {
        self.ask(r, "POST", path.into(), vec![("content-type", "application/json".into())], v.to_string().into_bytes());
    }
    fn me(&self) -> String {
        enc(self.cfg.edit.as_deref().unwrap_or(""))
    }
    fn url(&self, what: &str) -> String {
        format!("/api/room/{}/{what}?m={}", enc(&self.id), self.me())
    }
    fn file_url(&self) -> String {
        // (a file that is itself what is shared has no path)
        let path = self.cfg.path.trim_start_matches('/');
        format!("/api/raw/{}{}{}", enc(&self.cfg.loc), if path.is_empty() { "" } else { "/" }, enc(path))
    }
    fn waits(&self, f: impl Fn(&Req) -> bool) -> bool {
        self.reqs.values().any(f)
    }

    fn join(&mut self) {
        let Some(edit) = self.cfg.edit.clone() else { return };
        self.phase = Phase::Joining;
        // answers to what was asked before are to nobody
        self.reqs.clear();
        self.early.clear();
        self.saving = false;
        let v = json!({ "loc": self.cfg.loc, "path": self.cfg.path, "edit": edit, "app": M::NAME, "shape": SET * 1000 + M::SHAPE, "room": (!self.of.0.is_empty()).then_some(&self.of.0), "key": self.key });
        self.ask_json(Req::Join, "/api/room/join", v);
    }

    /// Later again, each time a little later.
    fn later(&mut self) {
        self.retries = (self.retries + 1).min(6);
        self.retry_at = self.now + (400 << self.retries);
        if self.phase != Phase::Looking && self.phase != Phase::Ended {
            self.phase = Phase::Out;
            // it comes in anew, so an answer still on its way is to nobody
            self.reqs.clear();
            self.saving = false;
        }
    }
    fn lost(&mut self) {
        self.offline_since.get_or_insert(self.now);
        self.later();
    }

    // ---- each frame -------------------------------------------------------------------------------

    /// To be called before the app's own work in each frame, and at least a few times a second.
    /// `now`: milliseconds of any clock that only goes forward. True: the app's document changed.
    pub fn frame(&mut self, app: &mut M::App, now: u64, inputs: impl IntoIterator<Item = In>) -> bool {
        // the person's own first: it was done before what comes in now, while it could be done
        let could = self.writable();
        self.now = now;
        let mut shown = false;
        self.own(app, could);
        for i in inputs {
            shown |= self.input(app, i);
        }
        if self.phase == Phase::Out && now >= self.retry_at && self.cfg.edit.is_some() {
            self.join();
        }
        if self.phase == Phase::Looking && now >= self.retry_at && !self.waits(|r| matches!(r, Req::Join)) && (self.lock.is_some() || self.error.as_deref() == Some("other")) {
            self.join();
        }
        if self.live.is_none() && self.phase == Phase::Out && (self.cfg.edit.is_none() || self.retries > 0) {
            shown |= self.begin_offline(app);
        }
        self.send(app);
        self.keep();
        self.say();
        shown
    }

    fn own(&mut self, app: &mut M::App, writable: bool) {
        let Some(l) = &mut self.live else { return };
        // (looked at all the same now and then, should an app forget to say)
        let rev = M::rev(app);
        if self.rev == Some(rev) && self.now < self.looked_at + 2000 {
            return;
        }
        self.looked_at = self.now;
        if !writable {
            l.put_back(app);
            self.rev = Some(M::rev(app));
            return;
        }
        match l.local(app) {
            Ok(true) => {
                self.changed_at = self.now;
                self.unsaved_since.get_or_insert(self.now);
                self.keep_due = true;
            }
            Ok(false) => {}
            Err(e) => self.error = Some(format!("a change could not be taken over: {e}")),
        }
        self.rev = Some(M::rev(app));
    }

    /// Without a connection: with what was kept, or the copy of the file there is.
    fn begin_offline(&mut self, app: &mut M::App) -> bool {
        let peer = self.peer();
        if let Some(k) = self.cfg.kept.take() {
            if self.restore(app, &k, peer).is_some() {
                self.offline_since.get_or_insert(self.now);
                return true;
            }
        }
        let Some((etag, file)) = self.cfg.file.take() else { return false };
        if let Err(e) = M::open(app, &self.cfg.name, &file) {
            self.error = Some(e);
            return false;
        }
        let Ok((l, _)) = Live::<M>::seed(0, peer, app) else { return false };
        self.vv = l.sh.vv();
        self.vvs = vec![Had { seq: 0, all: self.vv.clone(), own: VersionVector::default() }];
        self.live = Some(l);
        self.base = file;
        self.etag = etag;
        self.offline_since.get_or_insert(self.now);
        true
    }

    fn restore(&mut self, app: &mut M::App, k: &[u8], peer: u64) -> Option<()> {
        let n = u32_at(k, 0)?;
        let h: Value = serde_json::from_slice(k.get(4..4 + n)?).ok()?;
        if h["shape"] != M::SHAPE || h["app"] != M::NAME {
            return None;
        }
        let b = h["base"].as_u64()? as usize;
        let base = k.get(4 + n..4 + n + b)?;
        let snap = k.get(4 + n + b..)?;
        M::open(app, &self.cfg.name, base).ok()?;
        let mut l = Live::<M>::attach(h["slot"].as_u64()? as u32, peer, app, &[snap.to_vec()]).ok()?;
        self.vv = VersionVector::decode(&un64(h["vv"].as_str()?)?).ok()?;
        let saved = VersionVector::decode(&un64(h["saved_vv"].as_str()?)?).ok()?;
        l.sh.sent_is(self.vv.clone());
        self.of = (h["room"].as_str()?.into(), h["slot"].as_u64()? as u32);
        self.seq = h["seq"].as_u64()?;
        self.saved = h["saved"].as_u64()?;
        self.pushes = h["pushes"].as_u64()?;
        self.key = h["key"].as_str()?.into();
        self.unsure = h["unsure"].as_array()?.iter().filter_map(|u| Some((u[0].as_u64()?, VersionVector::decode(&un64(u[1].as_str()?)?).ok()?))).collect();
        self.etag = h["etag"].as_str()?.into();
        self.shared = h["shared"].as_bool()?;
        self.checkout = h["checkout"].as_bool()?;
        self.vvs = vec![Had { seq: self.saved, all: saved, own: VersionVector::default() }, Had { seq: self.seq, all: self.vv.clone(), own: VersionVector::default() }];
        self.coarse = true;
        self.base = base.to_vec();
        self.live = Some(l);
        self.unsaved_since = Some(self.now);
        Some(())
    }

    /// What it takes to go on later, on this machine: for a document nobody else writes.
    fn keep(&mut self) {
        if !self.alone() && std::mem::take(&mut self.kept) {
            // others write it now: what is here is nobody's to go on with later
            self.out.push_back(Out::Keep(None));
        }
        // a big one less often; without a connection sooner, as this is the only place it is in
        let every = if self.offline_since.is_some() { KEEP_MS / 4 } else { KEEP_MS } + self.kept_len / 1000;
        if !self.keep_due || !self.keep_soon && self.now < self.kept_at + every || !self.alone() {
            return;
        }
        let Some(l) = &self.live else { return };
        let Ok(snap) = l.sh.snapshot() else { return };
        let h = json!({
            "app": M::NAME, "shape": M::SHAPE, "room": self.of.0, "slot": self.of.1, "seq": self.seq, "saved": self.saved, "etag": self.etag, "shared": self.shared, "checkout": self.checkout,
            "pushes": self.pushes, "unsure": self.unsure.iter().map(|(n, v)| json!([n, b64(&v.encode())])).collect::<Vec<_>>(), "key": self.key, "vv": b64(&self.vv.encode()), "saved_vv": b64(&self.in_file().encode()), "base": self.base.len(),
        })
        .to_string();
        let mut b = Vec::with_capacity(4 + h.len() + self.base.len() + snap.len());
        b.extend_from_slice(&(h.len() as u32).to_le_bytes());
        b.extend_from_slice(h.as_bytes());
        b.extend_from_slice(&self.base);
        b.extend_from_slice(&snap);
        self.kept_len = b.len() as u64;
        self.out.push_back(Out::Keep(Some(b)));
        self.keep_due = false;
        self.keep_soon = false;
        self.kept = true;
        self.kept_at = self.now;
    }

    /// What the file is as of: what the room last wrote, and what others wrote since.
    fn in_file(&self) -> VersionVector {
        // (the first of all is the file the room began with)
        let mut v = self.vvs.iter().rev().find(|v| v.seq <= self.saved).or(self.vvs.first()).map(|v| v.all.clone()).unwrap_or_default();
        if self.vvs.is_empty() {
            // the room's beginning, which it does not have yet
            v = self.vv.clone();
        }
        for h in self.vvs.iter().filter(|h| self.taken.contains(&h.seq)) {
            v.merge(&h.own);
        }
        v
    }
    /// The room's list from its beginning.
    fn number<'a>(&mut self, list: impl Iterator<Item = &'a (u64, Vec<u8>)>) {
        self.vvs.clear();
        let mut all = VersionVector::default();
        for (n, b) in list {
            let own = LoroDoc::decode_import_blob_meta(b, false).map(|m| m.partial_end_vv).unwrap_or_default();
            all.merge(&own);
            self.vvs.push(Had { seq: *n, all: all.clone(), own });
        }
        self.vv.merge(&all);
        self.coarse = false;
    }
    fn has(&mut self, seq: u64, own: VersionVector) {
        self.seq = seq;
        // (not `vv`: that may have an own one already that comes after this)
        let mut all = self.vvs.last().map(|h| h.all.clone()).unwrap_or_default();
        all.merge(&own);
        self.vvs.push(Had { seq, all, own });
        // one at or before what is in the file is enough
        let first = self.vvs.iter().rposition(|v| v.seq <= self.saved).unwrap_or(0);
        self.vvs.drain(..first);
    }

    fn send(&mut self, app: &mut M::App) {
        if self.phase != Phase::Live || self.offline_since.is_some() {
            return;
        }
        if !self.ahead.is_empty() || self.top > self.seq {
            let g = *self.gap_since.get_or_insert(self.now);
            if self.now > g + GAP_MS && !self.waits(|r| matches!(r, Req::Log)) {
                self.fetch_log();
            }
        }
        let now = self.now;
        // pictures before what shows them
        let Some(l) = &mut self.live else { return };
        self.blobs_out.extend(l.model.uploads());
        if !self.reqs.values().any(|r| matches!(r, Req::BlobPut(_))) {
            if let Some((h, b)) = self.blobs_out.front().cloned() {
                let u = self.url(&format!("blob/{h}"));
                self.ask(Req::BlobPut(h), "PUT", u, vec![], b.to_vec());
            }
        }
        for h in self.live.as_ref().map(|l| l.model.wanted()).unwrap_or_default() {
            if self.blobs_wait.get(&h).is_none_or(|t| now > *t) {
                self.blobs_wait.insert(h.clone(), now + 5000);
                let u = self.url(&format!("blob/{h}"));
                self.ask(Req::BlobGet(h), "GET", u, vec![], vec![]);
            }
        }
        if self.write && self.lock.is_none() && self.blobs_out.is_empty() && !self.waits(|r| matches!(r, Req::Push(_) | Req::Seed)) && now >= self.pushed_at + PUSH_MS {
            if self.pushing.is_none() {
                self.pushing = self.live.as_mut().and_then(|l| l.outgoing());
            }
            if let (Some(b), Some(l)) = (self.pushing.clone(), &self.live) {
                let vv = l.sh.sent_vv();
                self.pushes += 1;
                self.unsure.push((self.pushes, vv.clone()));
                self.pushed_at = now;
                let u = format!("{}&n={}", self.url("push"), self.pushes);
                self.ask(Req::Push(vv), "POST", u, vec![], b);
            }
        }
        if now >= self.placed_at + AT_MS && !self.waits(|r| matches!(r, Req::At)) {
            if let Some(l) = &self.live {
                let at = l.model.place(&l.sh, app);
                if at != self.placed {
                    self.placed = at.clone();
                    self.placed_at = now;
                    let (u, m) = (format!("/api/room/{}/at", enc(&self.id)), self.cfg.edit.clone());
                    self.ask_json(Req::At, &u, json!({ "m": m, "at": at }));
                }
            }
        }
        self.save(app);
    }

    fn save(&mut self, app: &mut M::App) {
        if !self.unsaved() {
            self.unsaved_since = None;
            self.want_save = false;
        }
        if !self.write || self.saving || self.pending() || !self.ahead.is_empty() || self.waits(|r| matches!(r, Req::Outside(_) | Req::Merged(..) | Req::Push(_) | Req::Log)) {
            return;
        }
        if self.seq < self.saved.max(self.taken.iter().copied().max().unwrap_or(0)) {
            // something that is in the file is still on its way
            return;
        }
        let mine = self.saver == Some(self.slot);
        if let (true, Some(e)) = (mine || self.want_save, self.outside.clone()) {
            let u = self.file_url();
            self.ask(Req::Outside(e), "GET", u, vec![], vec![]);
            return;
        }
        if self.compact && mine && self.seq == self.saved && self.seq > 0 && !self.waits(|r| matches!(r, Req::Snapshot)) {
            if let Some(Ok(b)) = self.live.as_ref().map(|l| l.sh.snapshot()) {
                self.compact = false;
                let u = format!("{}&seq={}", self.url("snapshot"), self.seq);
                self.ask(Req::Snapshot, "POST", u, vec![], b);
            }
        }
        if self.seq <= self.saved || self.now < self.save_after {
            return;
        }
        // a big document is written less often: at most a twentieth of the time goes into it
        let since = *self.unsaved_since.get_or_insert(self.now);
        let idle = IDLE_MS.max(self.save_cost * 20);
        let due = self.now > self.changed_at + idle || self.now > since + UNSAVED_MS.max(self.save_cost * 40);
        if !(self.want_save || mine && due) {
            return;
        }
        match M::save(app, &self.cfg.name) {
            Ok(b) => {
                self.saving = true;
                self.want_save = false;
                let h = vec![
                    ("if-match", self.etag.clone()),
                    ("x-edit-id", self.cfg.edit.clone().unwrap_or_default()),
                    ("x-room", self.id.clone()),
                    ("x-room-seq", self.seq.to_string()),
                ];
                let (u, r) = (self.file_url(), Req::Save(self.seq));
                self.ask(r, "PUT", u, h, b);
            }
            Err(e) => {
                self.error = Some(e);
                self.save_after = self.now + 30_000;
            }
        }
    }

    /// How long the app took to make the file (the host's clock can't be asked in between).
    pub fn save_took(&mut self, ms: u64) {
        self.save_cost = ms;
    }

    fn fetch_log(&mut self) {
        let u = format!("{}&after={}", self.url("log"), if self.coarse || self.phase == Phase::Loading { 0 } else { self.seq });
        self.ask(Req::Log, "GET", u, vec![], vec![]);
    }

    // ---- what comes in ------------------------------------------------------------------------------

    fn input(&mut self, app: &mut M::App, i: In) -> bool {
        match i {
            In::Save => {
                self.want_save = true;
                // whoever says this may be about to leave
                self.keep_now();
                false
            }
            In::Comments(ops) => {
                if !self.writable() {
                    return false;
                }
                let Some(l) = &mut self.live else { return false };
                match l.aside(app, |app| M::comments(app, &ops)) {
                    Ok(done) => {
                        self.changed_at = self.now;
                        self.unsaved_since.get_or_insert(self.now);
                        self.keep_due = true;
                        self.rev = Some(M::rev(app));
                        self.out.push_back(Out::Commented(done));
                        true
                    }
                    Err(e) => {
                        log::error!("osada: comments: {e}");
                        false
                    }
                }
            }
            In::Online(None) => {
                self.offline_since.get_or_insert(self.now);
                self.cfg.edit = None;
                self.reqs.clear();
                self.saving = false;
                if !matches!(self.phase, Phase::Ended | Phase::Looking) {
                    self.phase = Phase::Out;
                }
                false
            }
            In::Online(Some(edit)) => {
                self.retries = 0;
                self.cfg.edit = Some(edit);
                if self.phase != Phase::Ended {
                    self.join();
                }
                false
            }
            In::Event(e) => self.event(app, e),
            In::Http { id, status, etag, body } => match self.reqs.remove(&id) {
                Some(r) => self.answer(app, r, status, etag, body),
                None => false,
            },
        }
    }

    fn event(&mut self, app: &mut M::App, e: Value) -> bool {
        if self.phase == Phase::Joining {
            // it may be about the room that is about to be told of, and newer than that
            self.early.push(e);
            return false;
        }
        if e["room"].as_str().is_some_and(|r| r != self.id) {
            return false;
        }
        match e["kind"].as_str().unwrap_or("") {
            "up" => {
                if let Some(n) = e["seq"].as_u64().filter(|n| *n > self.seq || self.phase == Phase::Loading) {
                    // (loading: the numbers here are the last room's still)
                    self.ahead.insert(n, e["b"].as_str().and_then(un64));
                    if e["b"].is_null() && self.phase == Phase::Live && !self.waits(|r| matches!(r, Req::Log)) {
                        self.fetch_log();
                    }
                }
                self.catch_up(app)
            }
            "state" if e["n"].as_u64().is_some_and(|n| n < self.state_n) => false,
            "state" => {
                self.state(&e);
                // the document was made (by somebody else): in
                if self.phase == Phase::Loading && !self.entry.seed && self.entry.log.is_none() && e["live"] == true && !self.waits(|r| matches!(r, Req::Log)) {
                    self.fetch_log();
                }
                self.show(app)
            }
            "at" => {
                if let (Some(s), Some(u)) = (e["slot"].as_u64(), e["user"].as_str()) {
                    self.members.insert(s as u32, (u.into(), e["at"].clone()));
                }
                self.show(app)
            }
            "blob" => {
                if let Some(h) = e["hash"].as_str() {
                    self.blobs_wait.remove(h);
                }
                false
            }
            "moved" => {
                match (e["loc"].as_str(), e["path"].as_str()) {
                    (Some(l), Some(p)) => {
                        self.cfg.loc = l.into();
                        self.cfg.path = p.into();
                        if let Some(n) = p.rsplit('/').next().filter(|n| !n.is_empty()) {
                            self.cfg.name = n.into();
                        }
                    }
                    _ => self.phase = Phase::Ended,
                }
                false
            }
            "gone" => {
                self.phase = Phase::Ended;
                false
            }
            "again" => {
                self.id.clear();
                self.of = Default::default();
                self.live = None;
                self.later();
                false
            }
            _ => false,
        }
    }

    /// This client's own doing made `etag` the room's version of the file.
    /// False: a state that came before the answer said so already, and what else there is since.
    fn now_is(&mut self, etag: String) -> bool {
        if self.told.contains(&etag) {
            return false;
        }
        self.ahead_of = Some(etag.clone());
        self.etag = etag;
        true
    }

    fn state(&mut self, e: &Value) {
        self.state_n = e["n"].as_u64().unwrap_or(0);
        self.saver = e["saver"].as_u64().map(|x| x as u32);
        self.compact = e["compact"] == true;
        self.top = e["seq"].as_u64().unwrap_or(0);
        if let Some(s) = e["etag"].as_str() {
            if self.told.back().is_none_or(|t| t != s) {
                self.told.push_back(s.into());
            }
            if self.told.len() > 20 {
                self.told.pop_front();
            }
            if self.ahead_of.as_deref() == Some(s) {
                self.ahead_of = None;
            }
            if self.ahead_of.is_none() {
                self.outside = e["outside"].as_str().map(Into::into);
                self.taken = e["taken"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect();
                let saved = e["saved"].as_u64().unwrap_or(0);
                if self.phase == Phase::Loading {
                    (self.entry.etag, self.entry.saved) = (s.into(), saved);
                } else {
                    (self.etag, self.saved) = (s.into(), saved);
                }
            }
        }
        self.members = e["members"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| Some((m["slot"].as_u64()? as u32, (m["user"].as_str()?.to_string(), m["at"].clone()))))
            .collect();
        if let Some(me) = e["members"].as_array().into_iter().flatten().find(|m| m["slot"].as_u64() == Some(self.slot.into())) {
            self.write = me["write"] == true;
        }
    }
    fn show(&mut self, app: &mut M::App) -> bool {
        let o: Vec<Other> = self.members.iter().filter(|(s, m)| **s != self.slot && !m.1.is_null()).map(|(s, m)| Other { slot: *s, user: m.0.clone(), at: m.1.clone() }).collect();
        if let Some(l) = &mut self.live {
            l.model.show(&l.sh, app, &o);
        }
        true
    }

    /// Takes in what came, as far as nothing is missing.
    fn catch_up(&mut self, app: &mut M::App) -> bool {
        if self.live.is_none() || self.phase != Phase::Live {
            return false;
        }
        let mut now = Vec::new();
        let mut n = self.seq;
        while let Some(Some(_)) = self.ahead.get(&(n + 1)) {
            n += 1;
            now.extend(self.ahead.remove(&n).flatten().map(|b| (n, b)));
        }
        self.ahead.retain(|k, _| *k > n);
        if self.ahead.is_empty() && self.top <= n {
            self.gap_since = None;
        }
        self.take_in(app, now)
    }

    fn take_in(&mut self, app: &mut M::App, ups: Vec<(u64, Vec<u8>)>) -> bool {
        if ups.is_empty() {
            return false;
        }
        let Some(l) = &mut self.live else { return false };
        let whole = self.seq == 0;
        // (an empty one is this client's own)
        if let Err(e) = l.hear(app, ups.iter().filter(|u| !u.1.is_empty()).map(|u| u.1.as_slice()), whole) {
            // it does not fit: everything anew from the room
            log::warn!("osada: an update could not be taken in: {e}");
            self.seq = 0;
            self.fetch_log();
            return true;
        }
        let here = l.sh.vv();
        for (n, b) in ups {
            let mut own = match self.mine.remove(&n) {
                Some(v) => v,
                None => LoroDoc::decode_import_blob_meta(&b, false).map(|m| m.partial_end_vv).unwrap_or_default(),
            };
            if !here.includes_vv(&own) {
                own = VersionVector::default();
            }
            self.vv.merge(&own);
            if n > self.seq {
                self.has(n, own);
            }
        }
        self.changed_at = self.now;
        self.unsaved_since.get_or_insert(self.now);
        self.rev = Some(M::rev(app));
        self.keep_due = true;
        self.show(app);
        true
    }

    fn answer(&mut self, app: &mut M::App, r: Req, status: u16, etag: Option<String>, body: Vec<u8>) -> bool {
        let ok = (200..300).contains(&status);
        let v = || serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null);
        let why = || v()["error"].as_str().map(str::to_string);
        // osada does not answer (it restarts, there is no net), or an edge does not reach it
        let away = status == 0 || (500..600).contains(&status) && status != 507;
        if away && !matches!(r, Req::At | Req::Snapshot | Req::BlobGet(_)) {
            if matches!(r, Req::Save(_)) {
                self.saving = false;
                self.want_save = true;
            }
            self.lost();
            return false;
        }
        if ok && matches!(r, Req::Seed | Req::Merged(..)) {
            // states told before this one are old now
            self.state_n = self.state_n.max(v()["n"].as_u64().unwrap_or(0));
        }
        match r {
            Req::Join => {
                let mut did = self.joined(app, status, &v(), why());
                for e in std::mem::take(&mut self.early) {
                    did |= self.event(app, e);
                }
                return did;
            }
            Req::Base if ok => {
                self.entry.base = Some(body);
                return self.enter(app);
            }
            Req::Log if ok => {
                let l = read_log(&body);
                if self.phase == Phase::Loading {
                    self.entry.log = Some(l);
                    return self.enter(app);
                }
                if self.coarse {
                    let had = self.vv.clone();
                    let seq = self.seq;
                    self.number(l.iter().filter(|x| x.0 <= seq));
                    self.vv = had;
                }
                let l: Vec<_> = l.into_iter().filter(|x| x.0 > self.seq).collect();
                let last = l.last().map_or(self.seq, |x| x.0);
                self.ahead.retain(|k, _| *k > last);
                let a = self.take_in(app, l);
                return self.catch_up(app) | a;
            }
            Req::Seed if ok => {
                let n = v()["seq"].as_u64().unwrap_or(1);
                self.saved = n;
                self.has(n, self.vv.clone());
                self.seeding = None;
                self.phase = Phase::Live;
            }
            Req::Push(vv) if ok => {
                self.pushing = None;
                self.unsure.clear();
                self.retries = 0;
                let n = v()["seq"].as_u64().unwrap_or(0);
                self.vv.merge(&vv);
                if n == self.seq + 1 {
                    self.has(n, vv);
                } else if n > self.seq {
                    // others' in between are on their way; mine needs no taking in
                    self.ahead.insert(n, Some(Vec::new()));
                    self.mine.insert(n, vv);
                }
                return self.catch_up(app);
            }
            Req::BlobPut(h) => {
                if ok || status != 429 {
                    // refused (too big, too many): the document goes on without the others seeing it
                    if !ok {
                        self.error = why();
                    }
                    self.blobs_out.retain(|b| b.0 != h);
                }
            }
            Req::BlobGet(h) if ok => {
                self.blobs_wait.remove(&h);
                if let Some(l) = &mut self.live {
                    return l.model.blob(&l.sh, &h, body, app);
                }
            }
            Req::BlobGet(_) | Req::At | Req::Snapshot => {}
            Req::Save(seq) => {
                self.saving = false;
                if ok {
                    self.error = None;
                    self.saved = self.saved.max(seq);
                    if etag.or_else(|| v()["etag"].as_str().map(Into::into)).is_none_or(|e| self.now_is(e)) {
                        self.outside = None;
                        self.taken.clear();
                    }
                    self.unsaved_since = None;
                    self.keep_due = true;
                } else if status == 412 {
                    // somebody saved it or changed it meanwhile: the room's state says which
                    self.want_save = true;
                    self.save_after = self.now + 500;
                } else {
                    // no space, locked, not allowed any more
                    self.error = Some(why().unwrap_or_else(|| format!("not saved ({status})")));
                    self.save_after = self.now + 10_000;
                    self.unsaved_since = Some(self.now);
                }
            }
            Req::Outside(e) if ok => {
                let e = etag.unwrap_or(e);
                // (taken in by another meanwhile)
                if self.outside.is_some() && e != self.etag && !self.coarse && self.seq >= self.saved.max(self.taken.iter().copied().max().unwrap_or(0)) {
                    self.merge(app, &body, &e);
                }
            }
            Req::Merged(u, etag) if ok => {
                self.want_save = true;
                if self.now_is(etag) {
                    self.outside = None;
                    if !u.is_empty() {
                        self.taken.extend(v()["seq"].as_u64());
                    }
                }
                if let Some(n) = v()["seq"].as_u64().filter(|n| *n > self.seq && !u.is_empty()) {
                    self.ahead.insert(n, Some(u));
                    return self.catch_up(app);
                }
            }
            Req::Merged(..) if status == 409 => {}
            Req::Look if status == 304 || self.looks && etag.as_ref() == Some(&self.etag) => {}
            Req::Look if ok => {
                match M::open(app, &self.cfg.name, &body) {
                    Ok(()) => {
                        self.etag = etag.unwrap_or_default();
                        self.looks = true;
                    }
                    Err(e) => self.error = Some(e),
                }
                return true;
            }
            Req::Push(_) if status == 423 => {
                self.lock = Some(v()["lock"].clone());
                self.later();
            }
            Req::Push(_) if status == 403 => self.write = false,
            Req::Push(_) if status == 413 => {
                self.error = why();
                self.pushing = None;
            }
            // not in the room any more (osada has started again, the editing ended), or somebody
            // else was first
            _ => self.later(),
        }
        false
    }

    fn joined(&mut self, app: &mut M::App, status: u16, v: &Value, why: Option<String>) -> bool {
        self.ahead_of = None;
        self.told.clear();
        self.offline_since = None;
        if let Some(s) = v["shared"].as_bool() {
            self.shared = s;
        }
        self.checkout = v["checkout"].as_u64().is_some();
        let was_locked = self.lock.take().is_some();
        if status == 409 {
            // the room was just made, or just went
            self.later();
            return false;
        }
        if !(200..300).contains(&status) {
            if status == 404 && self.live.is_some() && self.retries < 4 {
                // the editing is a new one in a moment
                self.later();
                return false;
            }
            self.error = Some(why.unwrap_or_else(|| format!("osada says {status}")));
            self.phase = Phase::Ended;
            return false;
        }
        if !v["lock"].is_null() || !v["other"].is_null() {
            self.lock = (!v["lock"].is_null()).then(|| v["lock"].clone());
            if !v["other"].is_null() {
                self.error = Some("other".into());
            }
            let looks = self.live.is_none();
            if self.live.is_none() {
                self.phase = Phase::Looking;
            } else {
                self.phase = Phase::Out;
            }
            self.retries = 5;
            self.retry_at = self.now + 10_000;
            if looks {
                // (each time: whoever has it locked goes on writing it)
                let u = self.file_url();
                let h = if self.looks { vec![("if-none-match", self.etag.clone())] } else { vec![] };
                self.ask(Req::Look, "GET", u, h, vec![]);
            }
            return false;
        }
        self.error = None;
        self.retries = 0;
        let id = v["room"].as_str().unwrap_or("").to_string();
        // kept from an earlier time: goes on with that when there is something in it nobody has
        if self.live.is_none() && !was_locked {
            if let Some(k) = self.cfg.kept.take() {
                let peer = self.peer();
                self.restore(app, &k, peer);
                if !self.unsaved() {
                    self.live = None;
                }
            }
        }
        // (a beginning whose way to the room is not known may not be the one the room has)
        let same = self.live.is_some() && self.of.0 == id && (if self.seeding.is_some() { v["seed"] == true || v["live"] == true && v["mine"] == true } else { v["live"] == true }) && v["seq"].as_u64().is_some_and(|n| n >= self.seq);
        // the last room is gone with everything in it in the file: what it had of ours is there too
        let mut had = self.in_file();
        if let Some(n) = v["old"]["push"].as_u64() {
            had = self.vv.clone();
            for (_, v) in self.unsure.iter().filter(|u| u.0 <= n) {
                had.merge(v);
            }
        }
        self.slot = v["slot"].as_u64().unwrap_or(0) as u32;
        self.write = v["write"] == true;
        if same {
            self.id = id;
            self.of.1 = self.slot;
            if let Some(l) = &mut self.live {
                l.sh.slot = self.slot;
                M::begin(&l.sh, app);
            }
            let saved = self.saved;
            self.state(v);
            self.saved = self.saved.max(saved);
            self.phase = Phase::Live;
            self.placed = Value::Null;
            self.ahead.clear();
            self.mine.clear();
            self.blobs_wait.clear();
            if let Some(l) = &mut self.live {
                // an update whose answer got lost goes once more: the room can have it twice
                l.sh.sent_is(self.vv.clone());
            }
            self.pushing = None;
            if let Some(s) = self.seeding.clone().filter(|_| v["live"] != true) {
                self.phase = Phase::Loading;
                let u = self.url("seed");
                self.ask(Req::Seed, "POST", u, vec![], s);
            } else {
                self.seeding = None;
                self.fetch_log();
            }
            return self.show(app);
        }
        self.id = id;
        // (of this room from now on)
        self.ahead.clear();
        self.gap_since = None;
        self.phase = Phase::Loading;
        self.entry = Entry { seed: v["seed"] == true, had, ..Default::default() };
        let u = self.url("base");
        self.ask(Req::Base, "GET", u, vec![], vec![]);
        self.state(v);
        if v["live"] == true {
            let u = format!("{}&after=0", self.url("log"));
            self.ask(Req::Log, "GET", u, vec![], vec![]);
        } else if !self.entry.seed {
            // somebody else is making it; if that comes to nothing it is asked again
            self.retry_at = self.now + 3_000;
        }
        false
    }

    /// The file (and what happened since) is here: into the app with it.
    fn enter(&mut self, app: &mut M::App) -> bool {
        if self.entry.base.is_none() || !self.entry.seed && self.entry.log.is_none() {
            return false;
        }
        let e = std::mem::take(&mut self.entry);
        let base = e.base.unwrap_or_default();
        let peer = self.peer();
        let old = self.live.take();
        let mut fresh = old.is_some().then(|| M::fresh(app));
        let into = fresh.as_mut().unwrap_or(app);
        if let Err(e) = M::open(into, &self.cfg.name, &base) {
            self.error = Some(e);
            self.phase = Phase::Ended;
            return false;
        }
        let made = if e.seed {
            Live::<M>::seed(self.slot, peer, into).map(|(l, s)| (l, Some(s)))
        } else {
            let ups: Vec<Vec<u8>> = e.log.iter().flatten().map(|u| u.1.clone()).collect();
            Live::<M>::attach(self.slot, peer, into, &ups).map(|l| (l, None))
        };
        let (mut l, snap) = match made {
            Ok(x) => x,
            Err(e) => {
                self.error = Some(e.to_string());
                self.phase = Phase::Ended;
                return false;
            }
        };
        self.vv = VersionVector::default();
        self.vvs.clear();
        self.mine.clear();
        self.number(e.log.iter().flatten());
        self.seq = e.log.iter().flatten().last().map_or(0, |u| u.0);
        self.saved = e.saved;
        self.etag = e.etag;
        if let (Some(mut old), Some(mut theirs)) = (old, fresh) {
            // what was done here since the last save, on top of what the file is now
            let since = old.sh.doc.vv_to_frontiers(&e.had);
            // (as it is in the new room: it goes by the old one's names in between)
            let here = M::twin(&theirs);
            let mut then = M::fresh(app);
            let p = self.peer();
            let merged = old.local(app).is_ok()
                && M::open(&mut then, &self.cfg.name, &self.base).is_ok()
                && old.difference(&since, &mut then, &mut theirs, p).is_ok_and(|u| u.is_none_or(|u| old.hear(app, [u.as_slice()], false).is_ok()));
            if !merged {
                self.error = Some("what was changed here could not be put together with the file".into());
            }
            for (h, b) in l.model.wanted().into_iter().filter_map(|h| Some((h.clone(), old.model.bytes(&h)?))) {
                l.model.blob(&l.sh, &h, b.to_vec(), app);
            }
            M::align(here.as_ref().unwrap_or(&theirs), app);
            if l.follow(app).is_err() {
                self.error = Some("what was changed here could not be put together with the file".into());
            }
            self.unsaved_since = Some(self.now);
        }
        self.base = base;
        self.of = (self.id.clone(), self.slot);
        self.unsure.clear();
        self.seeding = snap.clone();
        if let Some(s) = snap {
            self.vv = l.seeded_vv();
            let u = self.url("seed");
            self.ask(Req::Seed, "POST", u, vec![], s);
        } else {
            self.phase = Phase::Live;
        }
        self.live = Some(l);
        self.pushing = None;
        self.placed = Value::Null;
        self.rev = None;
        self.keep_due = true;
        self.show(app);
        // what came while this was made
        self.ahead.retain(|n, _| *n > self.seq);
        self.catch_up(app);
        true
    }

    /// Somebody else wrote the file: what they changed against what the room last wrote is an update
    /// too, next to what was done here since. It goes to the room with the news that it is taken in,
    /// both or neither, so nobody does it twice; and comes from there like anybody's.
    fn merge(&mut self, app: &mut M::App, file: &[u8], etag: &str) {
        let (peer, since) = (self.peer(), self.in_file());
        let (mut then, mut theirs) = (M::fresh(app), M::fresh(app));
        let name = &self.cfg.name;
        let Some(l) = &self.live else { return };
        let u = M::open(&mut theirs, name, file)
            .and_then(|()| M::open(&mut then, name, &self.base))
            .and_then(|()| l.difference(&l.sh.doc.vv_to_frontiers(&since), &mut then, &mut theirs, peer).map_err(|e| e.to_string()))
            .unwrap_or_else(|e| {
                // it is no document (any more), or none that opens: the room's goes over it, osada's
                // versions have the other
                log::warn!("osada: the file as somebody else wrote it can't be taken in: {e}");
                None
            })
            .unwrap_or_default();
        let url = format!("{}&merged={}", self.url("push"), enc(etag));
        self.ask(Req::Merged(u.clone(), etag.into()), "POST", url, vec![], u);
    }
}
