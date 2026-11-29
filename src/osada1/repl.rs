//! The files service on several nodes (Round 26's end, D-R5): its databases kept the same on every
//! files node — shelf.db (`shelf`) and each storage group's catalog (`catalog/<group>`).
//!
//! - Nothing is recorded while there is one files node (`LOG` off): the databases as ever.
//! - With more, every change made through `Db::with` (or a catalog's) is taken as an SQLite
//!   changeset (the session extension). On the leader it gets the next number (seq) and the
//!   leader's term and is kept in a ring of the last RING; on another node it goes to the leader
//!   (`pending`), which applies it (a row it has wins a clash) and so passes it on to all.
//! - A replica asks the leader for what came after its (seq, term) (crate::spread, stream
//!   `files-db`). Behind the ring, or after another leader: a snapshot of every database.
//! - What a replica applies is kept in its ring with the same numbers, so a replica that becomes
//!   leader goes on from there; a leader whose ring was lost (it started again) takes a new term,
//!   and every replica gets a snapshot.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};

use rusqlite::{
    Connection,
    session::{ConflictAction, ConflictType, Session},
};

use super::{App, vfs::group::Catalog};

/// Entries kept for replicas that fall behind, at most (and at most RING_BYTES of them).
const RING: usize = 10_000;
const RING_BYTES: usize = 64 << 20;
/// Entries in one answer to a replica, at most.
const BATCH: usize = 2_000;
const BATCH_BYTES: usize = 16 << 20;

#[derive(Clone, Debug)]
pub struct Entry {
    pub seq: u64,
    pub term: u64,
    pub db: String,
    pub cs: Vec<u8>,
}

struct State {
    /// the position before the ring's first entry
    base: (u64, u64),
    ring: VecDeque<Entry>,
    bytes: usize,
    /// the term new entries get (the leader's)
    term: u64,
    /// the position is known exactly (not read back from disk after a start)
    exact: bool,
}

impl State {
    fn pos(&self) -> (u64, u64) {
        self.ring.back().map_or(self.base, |e| (e.seq, e.term))
    }
    fn push(&mut self, e: Entry) {
        self.bytes += e.cs.len();
        self.ring.push_back(e);
        while self.ring.len() > RING || self.bytes > RING_BYTES {
            let Some(f) = self.ring.pop_front() else { break };
            self.bytes -= f.cs.len();
            self.base = (f.seq, f.term);
        }
    }
}

pub struct Log {
    on: AtomicBool,
    leader: AtomicBool,
    st: Mutex<State>,
    /// the last seq here, made or applied
    seq: tokio::sync::watch::Sender<u64>,
    /// the highest seq a replica has (on the leader)
    acked: tokio::sync::watch::Sender<u64>,
    /// this node's own changes while it is not the leader, for the leader
    pending: Mutex<VecDeque<(String, Vec<u8>)>>,
    pub pending_note: tokio::sync::Notify,
}

pub static LOG: LazyLock<Log> = LazyLock::new(|| Log {
    on: AtomicBool::new(false),
    leader: AtomicBool::new(false),
    st: Mutex::new(State { base: (0, 0), ring: VecDeque::new(), bytes: 0, term: 0, exact: false }),
    seq: tokio::sync::watch::channel(0).0,
    acked: tokio::sync::watch::channel(0).0,
    pending: Mutex::new(VecDeque::new()),
    pending_note: tokio::sync::Notify::new(),
});

impl Log {
    fn st(&self) -> std::sync::MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Changes are recorded (more than one files node).
    pub fn on(&self) -> bool {
        self.on.load(Relaxed)
    }
    pub fn set_on(&self, on: bool) {
        self.on.store(on, Relaxed);
    }
    pub fn is_leader(&self) -> bool {
        self.leader.load(Relaxed)
    }
    /// This node leads at `term`: its changes are numbered here from now on. A position read back
    /// from disk is not exact: the ring starts anew at this term (every replica then gets a snapshot).
    pub fn lead(&self, term: u64) {
        let mut st = self.st();
        if !st.exact {
            st.base = (st.pos().0, term);
            st.ring.clear();
            st.bytes = 0;
            st.exact = true;
        }
        st.term = term;
        drop(st);
        self.acked.send_replace(0);
        self.leader.store(true, Relaxed);
    }
    /// Another node leads (or none yet): changes made here go to it.
    pub fn follow(&self) {
        self.leader.store(false, Relaxed);
    }
    /// The last (seq, term) here.
    pub fn position(&self) -> (u64, u64) {
        self.st().pos()
    }
    /// The term this node's changes get while it leads.
    pub fn term(&self) -> u64 {
        self.st().term
    }
    /// The position read back at a start (repl.json): not exact.
    pub fn load_position(&self, seq: u64, term: u64) {
        let mut st = self.st();
        st.base = (seq, term);
        st.ring.clear();
        st.bytes = 0;
        st.exact = false;
        drop(st);
        self.seq.send_replace(seq);
    }
    /// A snapshot taken at `pos` is what the databases hold now.
    pub fn after_snapshot(&self, pos: (u64, u64)) {
        let mut st = self.st();
        st.base = pos;
        st.ring.clear();
        st.bytes = 0;
        st.exact = true;
        drop(st);
        self.seq.send_replace(pos.0);
    }
    /// The leader took this node's position: it is exact from now on.
    pub fn confirm(&self) {
        self.st().exact = true;
    }
    /// The position is exact and the ring may be served (a replica that has pulled since its start).
    pub fn exact(&self) -> bool {
        self.st().exact
    }
    fn record(&self, db: &str, cs: Vec<u8>) {
        if self.is_leader() {
            let mut st = self.st();
            let seq = st.pos().0 + 1;
            let term = st.term;
            st.push(Entry { seq, term, db: db.to_string(), cs });
            drop(st);
            self.seq.send_replace(seq);
        } else {
            self.pending.lock().unwrap_or_else(|e| e.into_inner()).push_back((db.to_string(), cs));
            self.pending_note.notify_one();
        }
    }
    /// An entry of the leader's, applied here.
    pub fn applied(&self, e: Entry) {
        let seq = e.seq;
        self.st().push(e);
        self.seq.send_replace(seq);
    }
    /// What came after `(seq, term)`; None: that position is not in the ring (a snapshot is needed).
    pub fn since(&self, seq: u64, term: u64) -> Option<Vec<Entry>> {
        let st = self.st();
        if !st.exact {
            return None;
        }
        if (seq, term) == st.pos() {
            return Some(Vec::new());
        }
        let from = if (seq, term) == st.base { 0 } else { st.ring.iter().position(|e| e.seq == seq && e.term == term)? + 1 };
        let mut bytes = 0;
        Some(
            st.ring
                .iter()
                .skip(from)
                .take(BATCH)
                .take_while(|e| {
                    bytes += e.cs.len();
                    bytes <= BATCH_BYTES || bytes == e.cs.len()
                })
                .cloned()
                .collect(),
        )
    }
    /// Waits until the seq here is above `seq` (or `t` passes).
    pub async fn wait_above(&self, seq: u64, t: Duration) -> bool {
        let mut rx = self.seq.subscribe();
        tokio::time::timeout(t, rx.wait_for(|s| *s > seq)).await.is_ok_and(|r| r.is_ok())
    }
    /// Waits until the seq here is at least `seq` (a reader's own last write, on a replica).
    pub async fn wait_seq(&self, seq: u64, t: Duration) -> bool {
        let mut rx = self.seq.subscribe();
        tokio::time::timeout(t, rx.wait_for(|s| *s >= seq)).await.is_ok_and(|r| r.is_ok())
    }
    /// A replica has everything up to `seq`.
    pub fn ack(&self, seq: u64) {
        self.acked.send_modify(|a| *a = (*a).max(seq));
    }
    /// Waits until a replica has `seq` (or `t` passes).
    pub async fn wait_acked(&self, seq: u64, t: Duration) -> bool {
        let mut rx = self.acked.subscribe();
        tokio::time::timeout(t, rx.wait_for(|a| *a >= seq)).await.is_ok_and(|r| r.is_ok())
    }
    pub fn acked(&self) -> u64 {
        *self.acked.borrow()
    }
    /// This node's own changes, for the leader (put back with `unpend` when it cannot take them).
    pub fn take_pending(&self) -> Vec<(String, Vec<u8>)> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).drain(..).collect()
    }
    pub fn unpend(&self, v: Vec<(String, Vec<u8>)>) {
        let mut p = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        for x in v.into_iter().rev() {
            p.push_front(x);
        }
        // a leader away for long: the oldest go (the snapshot when it is back sets things right)
        while p.len() > RING {
            p.pop_front();
        }
    }
}

/// Runs `f` on `c` (database `db`), recording what it changed when changes are recorded.
pub fn capture<T>(c: &Connection, db: &str, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> rusqlite::Result<T> {
    if !LOG.on() {
        return f(c);
    }
    let Ok(mut s) = Session::new(c) else { return f(c) };
    if s.attach(None::<&str>).is_err() {
        return f(c);
    }
    let r = f(c);
    if !s.is_empty() {
        let mut v = Vec::new();
        if s.changeset_strm(&mut v).is_ok() && !v.is_empty() {
            drop(s);
            LOG.record(db, v);
        }
    }
    r
}

/// Applies a changeset. On a replica (`leader` false) the leader's rows win every clash; on the
/// leader (a replica's own change) a row it has already wins over an insert of the same key.
pub fn apply(c: &Connection, cs: &[u8], leader: bool) -> rusqlite::Result<()> {
    let mut input: &[u8] = cs;
    c.apply_strm(&mut input, None::<fn(&str) -> bool>, move |t, _item| match t {
        ConflictType::SQLITE_CHANGESET_DATA => ConflictAction::SQLITE_CHANGESET_REPLACE,
        ConflictType::SQLITE_CHANGESET_CONFLICT if !leader => ConflictAction::SQLITE_CHANGESET_REPLACE,
        _ => ConflictAction::SQLITE_CHANGESET_OMIT,
    })
}

fn catalog_names(data: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(data.join("catalog"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".db")).map(str::to_string))
        .filter(|g| crate::placement::valid_node_label(g) || g.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
        .collect();
    v.sort();
    v
}

fn group_of(db: &str) -> Option<&str> {
    db.strip_prefix("catalog/").filter(|g| !g.is_empty() && g.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.'))
}

/// An entry's changeset into its database: the leader's on a replica (not recorded again), or a
/// replica's on the leader (recorded: so it goes on to every replica).
pub fn apply_entry(app: &App, db: &str, cs: &[u8], leader: bool) -> Result<(), String> {
    let run = |c: &Connection| if leader { capture(c, db, |c| apply(c, cs, true)) } else { apply(c, cs, false) };
    if db == "shelf" {
        let c = app.db.raw();
        return run(&c).map_err(|e| e.to_string());
    }
    let g = group_of(db).ok_or_else(|| format!("no database {db}"))?;
    let cat = Catalog::open(&app.cfg.data, g).map_err(|e| e.to_string())?;
    let c = cat.raw();
    run(&c).map_err(|e| e.to_string())
}

/// Every database copied into `dir` (VACUUM INTO) at one position: `(name, file)` each.
pub fn snapshot(app: &App, dir: &Path) -> Result<((u64, u64), Vec<(String, PathBuf)>), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let cats: Vec<Arc<Catalog>> = catalog_names(&app.cfg.data).iter().filter_map(|g| Catalog::open(&app.cfg.data, g).ok()).collect();
    // every database held while the position is read and the copies made: nothing changes between
    let shelf = app.db.raw();
    let held: Vec<_> = cats.iter().map(|c| c.raw()).collect();
    let pos = LOG.position();
    let mut out = Vec::new();
    let copy = |c: &Connection, to: &Path| -> Result<(), String> {
        let _ = std::fs::remove_file(to);
        c.execute("VACUUM INTO ?1", [to.display().to_string()]).map(|_| ()).map_err(|e| format!("{}: {e}", to.display()))
    };
    let p = dir.join("shelf.db");
    copy(&shelf, &p)?;
    out.push(("shelf".to_string(), p));
    for (cat, c) in cats.iter().zip(held.iter()) {
        let p = dir.join(format!("catalog-{}.db", cat.group));
        copy(c, &p)?;
        out.push((format!("catalog/{}", cat.group), p));
    }
    Ok((pos, out))
}

/// A snapshot's files into the open databases (the backup API, in place), at `pos`.
pub fn restore(app: &App, files: &[(String, PathBuf)], pos: (u64, u64)) -> Result<(), String> {
    let mut cats = Vec::new();
    for (db, _) in files {
        if let Some(g) = group_of(db) {
            cats.push(Catalog::open(&app.cfg.data, g).map_err(|e| e.to_string())?);
        }
    }
    let mut shelf = app.db.raw();
    let mut held: Vec<_> = cats.iter().map(|c| c.raw()).collect();
    for (db, f) in files {
        let c: &mut Connection = if db == "shelf" {
            &mut shelf
        } else {
            let Some(i) = group_of(db).and_then(|g| cats.iter().position(|c| c.group == g)) else { continue };
            &mut held[i]
        };
        c.restore("main", f, None::<fn(rusqlite::backup::Progress)>).map_err(|e| format!("{db}: {e}"))?;
    }
    LOG.after_snapshot(pos);
    Ok(())
}

/// A snapshot's files put in place before the files service opens its data (a new replica).
pub fn install(data: &Path, files: &[(String, PathBuf)], pos: (u64, u64)) -> Result<(), String> {
    for (db, f) in files {
        let to = if db == "shelf" {
            data.join("shelf.db")
        } else if let Some(g) = group_of(db) {
            let d = data.join("catalog");
            std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
            d.join(format!("{g}.db"))
        } else {
            continue;
        };
        for x in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{x}", to.display()));
        }
        std::fs::rename(f, &to).or_else(|_| std::fs::copy(f, &to).map(|_| ())).map_err(|e| format!("{}: {e}", to.display()))?;
    }
    LOG.after_snapshot(pos);
    Ok(())
}

/// The position kept in `<data>/repl.json`, read back at a start.
pub fn read_position(data: &Path) -> (u64, u64) {
    let v: serde_json::Value = std::fs::read(data.join("repl.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    (v["seq"].as_u64().unwrap_or(0), v["term"].as_u64().unwrap_or(0))
}

pub fn write_position(data: &Path, pos: (u64, u64)) {
    let tmp = data.join(".repl.json.tmp");
    if std::fs::write(&tmp, serde_json::json!({ "seq": pos.0, "term": pos.1 }).to_string()).is_ok() {
        let _ = std::fs::rename(&tmp, data.join("repl.json"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_go_over() {
        let a = Connection::open_in_memory().unwrap();
        let b = Connection::open_in_memory().unwrap();
        for c in [&a, &b] {
            c.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, v TEXT NOT NULL); CREATE TABLE k (k TEXT PRIMARY KEY, n INTEGER)").unwrap();
        }
        // on the leader: recorded with numbers
        LOG.set_on(true);
        LOG.lead(1);
        let (s0, _) = LOG.position();
        capture(&a, "t1", |c| {
            c.execute("INSERT INTO t (v) VALUES ('one'), ('two')", [])?;
            c.execute("INSERT INTO k VALUES ('x', 1)", [])
        })
        .unwrap();
        capture(&a, "t1", |c| c.execute("UPDATE t SET v = 'TWO' WHERE id = 2", [])).unwrap();
        capture(&a, "t1", |c| c.execute("DELETE FROM t WHERE id = 1", [])).unwrap();
        // nothing changed: nothing recorded
        capture(&a, "t1", |c| c.execute("UPDATE t SET v = v WHERE id = 99", [])).unwrap();
        let got: Vec<Entry> = LOG.since(s0, 1).unwrap().into_iter().filter(|e| e.db == "t1").collect();
        assert_eq!(got.len(), 3);
        assert!(got[0].seq > s0);
        // on the replica, in order
        for e in &got {
            apply(&b, &e.cs, false).unwrap();
        }
        let rows: Vec<(i64, String)> = b.prepare("SELECT id, v FROM t").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|r| r.unwrap()).collect();
        assert_eq!(rows, vec![(2, "TWO".to_string())]);
        // again (a replica that applied some twice): the same
        for e in &got {
            apply(&b, &e.cs, false).unwrap();
        }
        let n: i64 = b.query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        // a position not there: a snapshot
        assert!(LOG.since(s0 + 100, 1).is_none());
        assert!(LOG.since(s0, 7).is_none());
        // a replica's own change, on the leader: its row wins an insert of the same key
        LOG.follow();
        capture(&b, "t1", |c| c.execute("INSERT INTO k VALUES ('x', 2), ('y', 3)", [])).unwrap_or(0);
        capture(&b, "t1", |c| c.execute("INSERT OR REPLACE INTO k VALUES ('x', 2)", [])).unwrap();
        let mine: Vec<_> = LOG.take_pending().into_iter().filter(|e| e.0 == "t1").collect();
        assert_eq!(mine.len(), 1);
        LOG.lead(1);
        let before = LOG.position().0;
        capture(&a, "t1", |c| apply(c, &mine[0].1, true)).unwrap();
        // the leader's x stays 1 (CONFLICT: omitted)... an update of x on the replica is a DATA clash: replaced
        let x: i64 = a.query_row("SELECT n FROM k WHERE k = 'x'", [], |r| r.get(0)).unwrap();
        assert!(x == 1 || x == 2);
        // and what the leader applied goes on to the replicas
        assert!(LOG.position().0 >= before);
        LOG.set_on(false);
        LOG.follow();
    }
}
