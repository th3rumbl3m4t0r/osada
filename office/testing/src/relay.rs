//! osada as the room's clients see it (src/osada1/rooms.rs), with a net that delays, loses answers
//! and goes away, for tests of the apps that need no server.

use std::collections::{BTreeMap, VecDeque};

use base64::Engine as _;
use osada_sync::live::Model;
use osada_sync::room::{Cfg, In, Out, Room};
use serde_json::{json, Value};

use crate::Rng;

struct Member {
    slot: u32,
    user: String,
    write: bool,
    at: Value,
    key: String,
}

struct TheRoom {
    id: String,
    base: Vec<u8>,
    shape: u32,
    etag: String,
    saved: u64,
    snap: Option<(u64, Vec<u8>)>,
    log: Vec<(u32, Vec<u8>)>,
    next: u32,
    live: bool,
    seeding: Option<String>,
    /// Whose document its beginning is.
    by: String,
    outside: Option<String>,
    taken: Vec<u64>,
    members: BTreeMap<String, Member>,
    blobs: BTreeMap<String, Vec<u8>>,
    pushes: BTreeMap<String, u64>,
    /// Goes up with each state told: a client sees which of two is newer.
    told: u64,
}

pub struct Osada {
    pub file: Vec<u8>,
    version: u32,
    room: Option<TheRoom>,
    rooms: u32,
    pub shared: bool,
    pub lock: Option<String>,
    pub checkout: bool,
    /// Editings that may only read.
    pub readers: Vec<String>,
    /// To whom, what.
    events: Vec<(String, Value)>,
    pub saves: u32,
    /// Rooms that are gone with everything saved: the last push of each slot they had.
    closed: BTreeMap<String, BTreeMap<String, u64>>,
}

impl TheRoom {
    fn seq(&self) -> u64 {
        self.snap.as_ref().map_or(0, |s| s.0) + self.log.len() as u64
    }
    fn state(&self) -> Value {
        json!({
            "n": self.told, "live": self.live, "seq": self.seq(), "saved": self.saved, "etag": self.etag, "outside": self.outside, "taken": self.taken, "compact": self.log.len() > 40,
            "saver": self.members.values().filter(|m| m.write).map(|m| m.slot).min(),
            "members": self.members.values().map(|m| json!({ "slot": m.slot, "user": m.user, "write": m.write, "at": m.at })).collect::<Vec<_>>(),
        })
    }
}

impl Osada {
    pub fn new(file: Vec<u8>) -> Osada {
        Osada { file, version: 1, room: None, rooms: 0, shared: true, lock: None, checkout: false, readers: vec![], events: vec![], saves: 0, closed: BTreeMap::new() }
    }
    pub fn etag(&self) -> String {
        format!("\"v{}\"", self.version)
    }
    fn tell(&mut self, but: &str, kind: &str, mut v: Value) {
        let Some(r) = &self.room else { return };
        v["kind"] = json!(kind);
        v["room"] = json!(r.id);
        for m in r.members.keys().filter(|m| *m != but) {
            self.events.push((m.clone(), v.clone()));
        }
    }
    fn tell_state(&mut self) {
        let s = self.room.as_mut().map(|r| {
            r.told += 1;
            r.state()
        });
        let s = s.unwrap_or_default();
        self.tell("", "state", s);
    }
    /// Somebody writes the file by another way.
    pub fn write(&mut self, file: Vec<u8>) {
        self.file = file;
        self.version += 1;
        let e = self.etag();
        if let Some(r) = &mut self.room {
            r.outside = Some(e);
        }
        self.tell_state();
    }
    pub fn left(&mut self, edit: &str) {
        let Some(r) = &mut self.room else { return };
        r.members.remove(edit);
        if r.members.is_empty() && (!r.live || r.saved >= r.seq()) {
            self.close();
        }
        self.tell_state();
    }
    fn close(&mut self) {
        if let Some(r) = self.room.take() {
            self.closed.insert(r.id, r.pushes);
        }
    }
    /// It starts again: the rooms are kept, their members come anew.
    pub fn restart(&mut self) {
        if let Some(r) = &mut self.room {
            r.members.clear();
            if !r.live {
                self.room = None;
            }
        }
        self.events.clear();
    }
    pub fn in_room(&self) -> usize {
        self.room.as_ref().map_or(0, |r| r.members.len())
    }

    fn http(&mut self, method: &str, path: &str, headers: &[(&'static str, String)], body: &[u8]) -> (u16, Option<String>, Vec<u8>) {
        let j = |s: u16, v: Value| (s, None, v.to_string().into_bytes());
        let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
        let head = |k: &str| headers.iter().find(|h| h.0 == k).map(|h| h.1.clone());
        let (p, q) = path.split_once('?').unwrap_or((path, ""));
        let q = |k: &str| q.split('&').find_map(|x| x.strip_prefix(k).and_then(|x| x.strip_prefix('='))).unwrap_or("").to_string();
        if p.starts_with("/api/raw/") {
            if method == "GET" {
                return (200, Some(self.etag()), self.file.clone());
            }
            if self.lock.is_some() {
                return j(423, json!({ "error": "locked" }));
            }
            if head("if-match") != Some(self.etag()) {
                return j(412, json!({ "error": "changed" }));
            }
            self.file = body.to_vec();
            self.version += 1;
            self.saves += 1;
            let e = self.etag();
            if let Some(r) = self.room.as_mut().filter(|r| head("x-room").as_deref() == Some(&r.id)) {
                r.etag.clone_from(&e);
                r.saved = r.saved.max(head("x-room-seq").and_then(|s| s.parse().ok()).unwrap_or(0));
                r.outside = None;
                r.taken.clear();
            }
            self.tell_state();
            return j(200, json!({ "etag": e }));
        }
        if p == "/api/room/join" {
            let edit = v["edit"].as_str().unwrap_or("").to_string();
            let checkout = self.checkout.then_some(99);
            if let Some(l) = &self.lock {
                return j(200, json!({ "lock": { "by": l }, "shared": self.shared }));
            }
            if self.room.is_none() {
                self.rooms += 1;
                self.room = Some(TheRoom {
                    id: format!("room{}", self.rooms), base: self.file.clone(), shape: v["shape"].as_u64().unwrap_or(0) as u32, etag: self.etag(), saved: 0, snap: None, log: vec![], next: 1,
                    live: false, seeding: None, by: String::new(), outside: None, taken: vec![], members: BTreeMap::new(), blobs: BTreeMap::new(), pushes: BTreeMap::new(), told: 0,
                });
            }
            let old = self.closed.get(v["room"].as_str().unwrap_or("")).map(|p| json!({ "push": p.get(v["key"].as_str().unwrap_or("")).copied().unwrap_or(0) }));
            let etag = self.etag();
            let write = !self.readers.contains(&edit);
            let Some(r) = &mut self.room else { return j(500, json!({})) };
            if u64::from(r.shape) != v["shape"].as_u64().unwrap_or(0) {
                return j(200, json!({ "other": { "shape": r.shape }, "shared": self.shared }));
            }
            if r.members.is_empty() && r.live && r.saved >= r.seq() && r.etag != etag {
                self.close();
                return j(409, json!({ "error": "again" }));
            }
            if !r.members.contains_key(&edit) {
                r.members.insert(edit.clone(), Member { slot: r.next, user: format!("user of {edit}"), write, at: Value::Null, key: v["key"].as_str().unwrap_or("").into() });
                r.next += 1;
            }
            if r.live && r.etag != etag {
                r.outside = Some(etag);
            }
            let mut seed = false;
            if !r.live && r.seeding.as_ref().is_none_or(|s| *s == edit || !r.members.contains_key(s)) {
                r.seeding = Some(edit.clone());
                seed = true;
            }
            let mut o = r.state();
            o["room"] = json!(r.id);
            o["slot"] = json!(r.members[&edit].slot);
            o["seed"] = json!(seed);
            o["write"] = json!(write);
            o["shared"] = json!(self.shared);
            o["checkout"] = json!(checkout);
            o["old"] = json!(old);
            o["mine"] = json!(r.by == v["key"]);
            self.tell_state();
            return j(200, o);
        }
        let mut parts = p.trim_start_matches("/api/room/").splitn(3, '/');
        let (id, what, rest) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        let m = if what == "at" { v["m"].as_str().unwrap_or("").to_string() } else { q("m") };
        let locked = self.lock.clone();
        let Some(r) = self.room.as_mut().filter(|r| r.id == id && r.members.contains_key(&m)) else { return j(404, json!({ "error": "no room" })) };
        let slot = r.members[&m].slot;
        let write = r.members[&m].write;
        match what {
            "base" => (200, None, r.base.clone()),
            "log" => {
                let after: u64 = q("after").parse().unwrap_or(0);
                let mut out = Vec::new();
                let mut put = |s: u64, slot: u32, b: &[u8]| {
                    out.extend_from_slice(&s.to_le_bytes());
                    out.extend_from_slice(&slot.to_le_bytes());
                    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
                    out.extend_from_slice(b);
                };
                let first = r.snap.as_ref().map_or(0, |s| s.0);
                if let Some((n, b)) = r.snap.as_ref().filter(|s| after < s.0) {
                    put(*n, 0, b);
                }
                for (i, (s, b)) in r.log.iter().enumerate() {
                    if first + i as u64 + 1 > after {
                        put(first + i as u64 + 1, *s, b);
                    }
                }
                (200, None, out)
            }
            "seed" => {
                if r.live || r.seeding.as_deref() != Some(&m) {
                    return j(409, json!({ "error": "somebody else made it" }));
                }
                r.log.push((slot, body.to_vec()));
                r.live = true;
                r.by = r.members[&m].key.clone();
                r.saved = r.seq();
                let n = r.seq();
                self.tell_state();
                j(200, json!({ "seq": n, "n": self.room.as_ref().map(|r| r.told) }))
            }
            "push" | "blob" if method != "GET" && !write => j(403, json!({ "error": "no" })),
            "push" => {
                if let Some(l) = locked {
                    return j(423, json!({ "error": "locked", "lock": { "by": l } }));
                }
                let merged = q("merged").replace("%22", "\"");
                if !merged.is_empty() {
                    if r.outside.as_ref() != Some(&merged) {
                        return j(409, json!({ "error": "taken in already" }));
                    }
                    r.outside = None;
                    r.etag = merged;
                    if !body.is_empty() {
                        r.log.push((slot, body.to_vec()));
                    }
                    let n = r.seq();
                    if !body.is_empty() {
                        r.taken.push(n);
                        self.tell(&m, "up", json!({ "seq": n, "slot": slot, "b": base64::engine::general_purpose::STANDARD.encode(body) }));
                    }
                    self.tell_state();
                    return j(200, json!({ "seq": n, "n": self.room.as_ref().map(|r| r.told) }));
                }
                r.log.push((slot, body.to_vec()));
                r.pushes.insert(r.members[&m].key.clone(), q("n").parse().unwrap_or(0));
                let n = r.seq();
                let mut e = json!({ "seq": n, "slot": slot });
                if body.len() < 4000 {
                    e["b"] = json!(base64::engine::general_purpose::STANDARD.encode(body));
                }
                self.tell(&m, "up", e);
                j(200, json!({ "seq": n }))
            }
            "snapshot" => {
                let n: u64 = q("seq").parse().unwrap_or(0);
                let first = r.snap.as_ref().map_or(0, |s| s.0);
                if n > first && n <= r.seq() {
                    r.log.drain(..(n - first) as usize);
                    r.snap = Some((n, body.to_vec()));
                }
                j(200, json!({}))
            }
            "at" => {
                let (at, user) = (v["at"].clone(), r.members[&m].user.clone());
                if let Some(x) = r.members.get_mut(&m) {
                    x.at = at.clone();
                }
                self.tell(&m, "at", json!({ "slot": slot, "user": user, "at": at }));
                j(200, json!({}))
            }
            "blob" if method == "PUT" => {
                r.blobs.insert(rest.into(), body.to_vec());
                self.tell(&m, "blob", json!({ "hash": rest }));
                j(200, json!({}))
            }
            "blob" => r.blobs.get(rest).map_or_else(|| j(404, json!({})), |b| (200, None, b.clone())),
            _ => j(404, json!({})),
        }
    }
}

/// Somebody with the file open, and their way to osada.
pub struct Client<M: Model> {
    pub app: M::App,
    pub room: Room<M>,
    pub said: Value,
    pub kept: Option<Vec<u8>>,
    pub commented: Vec<osada_sync::comments::Done>,
    pub edit: String,
    pub online: bool,
    /// What is under way to it, in order, each from its time on.
    coming: VecDeque<(u64, In)>,
    answers: Vec<(u64, In)>,
}

pub struct World<M: Model> {
    pub osada: Osada,
    pub people: Vec<Client<M>>,
    pub now: u64,
    pub path: String,
    n: u32,
    /// The slowest answer, in ms.
    pub slow: u64,
    /// Of a hundred requests, how many get lost (half of them after osada did what they ask).
    pub lossy: usize,
    pub r: Rng,
    /// What went on, for a test that fails.
    pub trace: Vec<String>,
}

impl<M: Model> World<M> {
    pub fn new(path: &str, file: Vec<u8>, seed: u64) -> World<M> {
        World { osada: Osada::new(file), people: vec![], now: 1000, path: path.into(), n: 0, slow: 60, lossy: 0, r: Rng::new(seed), trace: vec![] }
    }
    fn edit(&mut self) -> String {
        self.n += 1;
        format!("e{}", self.n)
    }
    pub fn come(&mut self, app: M::App, online: bool, kept: Option<Vec<u8>>, file: Option<(String, Vec<u8>)>) -> usize {
        let edit = self.edit();
        let seed = 7919 * u64::from(self.n) + 0x1234_5678_9abc;
        let cfg = Cfg { loc: "home".into(), path: self.path.clone(), name: self.path.clone(), edit: online.then(|| edit.clone()), kept, file, shared: false, seed };
        self.people.push(Client { app, room: Room::new(cfg), said: Value::Null, kept: None, commented: vec![], edit, online, coming: VecDeque::new(), answers: vec![] });
        self.people.len() - 1
    }
    pub fn go(&mut self, i: usize) -> Client<M> {
        let c = self.people.remove(i);
        if c.online {
            self.osada.left(&c.edit);
        }
        c
    }
    pub fn net(&mut self, i: usize, on: bool) {
        if self.people[i].online == on {
            return;
        }
        let edit = self.edit();
        let c = &mut self.people[i];
        c.online = on;
        c.coming.clear();
        if on {
            c.edit.clone_from(&edit);
            c.coming.push_back((self.now + 50, In::Online(Some(edit))));
        } else {
            // osada hears of it a while later; here it is at once
            self.osada.left(&c.edit);
            for a in c.answers.iter_mut() {
                if let In::Http { status, body, .. } = &mut a.1 {
                    (*status, *body) = (0, vec![]);
                }
            }
            c.coming.push_back((self.now, In::Online(None)));
        }
    }
    /// Something person `i` does, and their app's next frame.
    pub fn does<T>(&mut self, i: usize, f: impl FnOnce(&mut M::App) -> T) -> T {
        let c = &mut self.people[i];
        if let Some((_, sh)) = c.room.model_mut() {
            M::begin(sh, &mut c.app);
        }
        let t = f(&mut c.app);
        c.room.frame(&mut c.app, self.now, []);
        t
    }
    pub fn tell(&mut self, i: usize, what: In) {
        self.people[i].coming.push_front((self.now, what));
    }
    pub fn restart(&mut self) {
        self.osada.restart();
        for i in 0..self.people.len() {
            if self.people[i].online {
                let e = self.edit();
                let c = &mut self.people[i];
                c.coming.clear();
                for a in c.answers.iter_mut() {
                    if let In::Http { status, body, .. } = &mut a.1 {
                        (*status, *body) = (0, vec![]);
                    }
                }
                c.edit.clone_from(&e);
                c.coming.push_back((self.now, In::Online(None)));
                c.coming.push_back((self.now + 300, In::Online(Some(e))));
            }
        }
    }

    /// One frame of everybody's app, 20 ms later.
    pub fn frame(&mut self) {
        self.now += 20;
        for i in 0..self.people.len() {
            let now = self.now;
            let c = &mut self.people[i];
            let mut ins = Vec::new();
            while c.coming.front().is_some_and(|x| x.0 <= now) {
                ins.extend(c.coming.pop_front().map(|x| x.1));
            }
            let (due, rest): (Vec<_>, Vec<_>) = c.answers.drain(..).partition(|a| a.0 <= now);
            c.answers = rest;
            ins.extend(due.into_iter().map(|a| a.1));
            c.room.frame(&mut c.app, now, ins);
            for o in c.room.take_out() {
                match o {
                    Out::Say(v) => c.said = v,
                    Out::Keep(k) => c.kept = k,
                    Out::Commented(d) => c.commented.extend(d),
                    Out::Http { id, method, path, headers, body } => {
                        let lost = !c.online || self.r.n(100) < self.lossy;
                        let done = !lost || c.online && self.r.n(2) == 0;
                        let (mut status, mut etag, mut answer) = (0, None, vec![]);
                        if done {
                            (status, etag, answer) = self.osada.http(method, &path, &headers, &body);
                        }
                        let said = if path.contains("join") { String::from_utf8_lossy(&answer).into_owned() } else { String::new() };
                        self.trace.push(format!("{now} {} {method} {path} {:?} {status}{} {said}", c.edit, headers.iter().filter(|h| h.0.contains("seq") || h.0.contains("match")).map(|h| &h.1).collect::<Vec<_>>(), if lost { " lost" } else { "" }));
                        if lost {
                            (status, etag, answer) = (0, None, vec![]);
                        }
                        let t = now + 5 + self.r.n(self.slow as usize) as u64;
                        c.answers.push((t, In::Http { id, status, etag, body: answer }));
                    }
                }
            }
            // events come in their order, a while later
            let ev = std::mem::take(&mut self.osada.events);
            for (to, e) in ev {
                let t = self.now + 5 + self.r.n(self.slow as usize) as u64;
                if let Some(c) = self.people.iter_mut().find(|c| c.edit == to && c.online) {
                    let t = c.coming.back().map_or(t, |x| x.0.max(t));
                    c.coming.push_back((t, In::Event(e)));
                }
            }
        }
    }
    pub fn run(&mut self, ms: u64) {
        let end = self.now + ms;
        while self.now < end {
            self.frame();
        }
    }
    /// Until everything is everywhere and in the file. False: it never was.
    pub fn settle(&mut self) -> bool {
        self.lossy = 0;
        for _ in 0..6000 {
            self.frame();
            let quiet = self.people.iter().all(|c| c.answers.is_empty() && c.coming.is_empty() && (!c.online || c.said["phase"] == "live" && !c.room.pending() && !c.room.unsaved()));
            if quiet && self.osada.events.is_empty() {
                return true;
            }
        }
        false
    }
    pub fn all_said(&self) -> String {
        self.people.iter().map(|c| format!("{}: {}\n", c.edit, c.said)).collect()
    }
}
