//! The cluster's logs (D-U31). Every node writes its own lines: auth and admin in its logs as
//! before, http and files in an outbox here (`<data>/logs/outbox.db`, written by a thread from a
//! channel, so a request never waits for the disk). The nodes send their lines to the logs
//! authority (node/logs.rs), which keeps the cluster's copy in `<data>/logs/logs.db`: a table per
//! dataset (`ds_<name>`) with typed columns, queried with the pipes of ql.rs.
use crate::ql::{self, ColType, Schemas, COMMON};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::{mpsc, Mutex, OnceLock};

/// One line as nodes send it: which log, its seq there, when (ms), what.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub log: String,
    pub seq: u64,
    pub time: u64,
    pub event: Value,
}

/// The datasets and their columns besides the common ones.
const DATASETS: &[(&str, &[(&str, ColType)])] = &[
    (
        "auth",
        &[
            ("event", ColType::Text),
            ("user", ColType::Text),
            ("name", ColType::Text),
            ("actor", ColType::Text),
            ("actor_name", ColType::Text),
            ("sid", ColType::Text),
            ("addr", ColType::Text),
            ("why", ColType::Text),
            ("ended", ColType::Text),
            ("factors", ColType::Text),
        ],
    ),
    ("admin", &[("event", ColType::Text), ("actor", ColType::Text), ("actor_name", ColType::Text), ("sid", ColType::Text), ("addr", ColType::Text), ("target", ColType::Text)]),
    (
        "http",
        &[
            ("front", ColType::Text),
            ("host", ColType::Text),
            ("site", ColType::Text),
            ("client", ColType::Text),
            ("method", ColType::Text),
            ("path", ColType::Text),
            ("query", ColType::Text),
            ("status", ColType::Int),
            ("bytes", ColType::Int),
            ("ms", ColType::Real),
            ("ua", ColType::Text),
            ("referer", ColType::Text),
            ("user", ColType::Text),
            ("sid", ColType::Text),
        ],
    ),
    (
        "files",
        &[
            ("op", ColType::Text),
            // Round 47: the item's classification (internal, restricted, confidential; empty: none)
            ("class", ColType::Text),
            ("user", ColType::Text),
            ("path", ColType::Text),
            ("to", ColType::Text),
            ("bytes", ColType::Int),
            ("how", ColType::Text),
            ("client", ColType::Text),
            ("sid", ColType::Text),
            ("saves", ColType::Int),
            ("secs", ColType::Int),
        ],
    ),
    // what people do besides files, signing in and administration (activity.rs)
    (
        "actions",
        &[
            ("event", ColType::Text),
            ("app", ColType::Text),
            ("user", ColType::Text),
            ("sid", ColType::Text),
            ("client", ColType::Text),
            ("target", ColType::Text),
            ("detail", ColType::Text),
            ("ref", ColType::Text),
            ("ua", ColType::Text),
        ],
    ),
    // the directory's users as they are now (no time range: made again before a query asks)
    (
        "users",
        &[
            ("name", ColType::Text),
            ("display", ColType::Text),
            ("ou", ColType::Text),
            ("state", ColType::Text),
            ("admin", ColType::Int),
            ("roles", ColType::Text),
            ("member_of", ColType::Text),
            ("access_to", ColType::Text),
            ("outside", ColType::Text),
            ("mailbox", ColType::Text),
            ("factors", ColType::Text),
            ("password_set", ColType::Time),
            ("password_days", ColType::Int),
            ("totp_set", ColType::Time),
            ("fido2_keys", ColType::Int),
            ("fido2_set", ColType::Time),
            ("unchanged_days", ColType::Int),
            ("last_sign_in", ColType::Time),
            ("secrets_here", ColType::Int),
            ("id", ColType::Text),
        ],
    ),
    ("alerts", &[("rule", ColType::Text), ("severity", ColType::Text), ("key", ColType::Text), ("count", ColType::Int), ("note", ColType::Text), ("detail", ColType::Text)]),
    ("bans", &[("action", ColType::Text), ("addr", ColType::Text), ("rule", ColType::Text), ("until", ColType::Time), ("times", ColType::Int), ("by", ColType::Text)]),
    // Stalwart's own (maillog.rs; `sid` is Stalwart's session, not osada's): sign-ins, bans and
    // changes in its administration (basic)
    (
        "mail_auth",
        &[
            ("event", ColType::Text),
            ("user", ColType::Text),
            ("account", ColType::Int),
            ("sid", ColType::Text),
            ("protocol", ColType::Text),
            ("addr", ColType::Text),
            ("why", ColType::Text),
            ("method", ColType::Text),
        ],
    ),
    // every message's way (mail): `sid` the SMTP session it came in (its delivery's too, by
    // `queue`), `span` the event's own
    (
        "mail_msg",
        &[
            ("event", ColType::Text),
            ("status", ColType::Text),
            ("sid", ColType::Text),
            ("span", ColType::Text),
            ("queue", ColType::Text),
            ("from", ColType::Text),
            ("to", ColType::Text),
            ("user", ColType::Text),
            ("account", ColType::Int),
            ("doc", ColType::Int),
            ("mailbox", ColType::Text),
            ("size", ColType::Int),
            ("code", ColType::Int),
            ("remote", ColType::Text),
            ("protocol", ColType::Text),
            ("details", ColType::Text),
        ],
    ),
    // what each session opened, read, changed (trace): `items` the messages' document ids
    (
        "mail_access",
        &[
            ("event", ColType::Text),
            ("user", ColType::Text),
            ("account", ColType::Int),
            ("sid", ColType::Text),
            ("protocol", ColType::Text),
            ("client", ColType::Text),
            ("mailbox", ColType::Text),
            ("items", ColType::Text),
            ("count", ColType::Int),
            ("what", ColType::Text),
        ],
    ),
];

/// Indexes besides `_time`'s.
const INDEXES: &[(&str, &str)] = &[
    ("http", "client"),
    ("http", "status"),
    ("http", "sid"),
    ("auth", "addr"),
    ("auth", "user"),
    ("auth", "sid"),
    ("admin", "sid"),
    ("files", "user"),
    ("files", "sid"),
    ("files", "class"),
    ("actions", "sid"),
    ("actions", "ref"),
    ("actions", "user"),
    ("bans", "addr"),
    ("mail_auth", "user"),
    ("mail_auth", "addr"),
    ("mail_msg", "sid"),
    ("mail_msg", "queue"),
    ("mail_msg", "user"),
    ("mail_access", "user"),
    ("mail_access", "sid"),
];

/// Lines the chain of one session shows of each kind, at most.
const CHAIN_ROWS: usize = 3000;

/// Every dataset with all its columns, the common ones first.
pub fn schemas() -> &'static Schemas {
    static S: OnceLock<Schemas> = OnceLock::new();
    S.get_or_init(|| {
        DATASETS
            .iter()
            .map(|(name, cols)| {
                let mut c: Vec<(String, ColType)> = COMMON.iter().map(|n| (n.to_string(), if *n == "_node" || *n == "_raw" { ColType::Text } else { ColType::Time })).collect();
                c.extend(cols.iter().map(|(n, t)| (n.to_string(), *t)));
                (name.to_string(), c)
            })
            .collect()
    })
}

fn col_value(v: Option<&Value>, t: ColType) -> rusqlite::types::Value {
    use rusqlite::types::Value as V;
    let Some(v) = v.filter(|v| !v.is_null()) else { return V::Null };
    match t {
        ColType::Text => V::Text(match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        }),
        ColType::Int | ColType::Time => match v {
            Value::Number(n) => n.as_i64().map(V::Integer).or_else(|| n.as_f64().map(|f| V::Integer(f as i64))).unwrap_or(V::Null),
            Value::String(s) => s.trim().parse::<i64>().map(V::Integer).unwrap_or(V::Null),
            Value::Bool(b) => V::Integer(i64::from(*b)),
            _ => V::Null,
        },
        ColType::Real => match v {
            Value::Number(n) => n.as_f64().map(V::Real).unwrap_or(V::Null),
            Value::String(s) => s.trim().parse::<f64>().map(V::Real).unwrap_or(V::Null),
            _ => V::Null,
        },
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn open_rw(path: &Path) -> Result<Connection, String> {
    let c = Connection::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000;").map_err(|e| e.to_string())?;
    Ok(c)
}

/// The logs authority's copy of every node's lines.
pub struct Store {
    w: Mutex<Connection>,
    r: Mutex<Connection>,
}

impl Store {
    pub fn open(dir: &Path) -> Result<Store, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = dir.join("logs.db");
        let w = open_rw(&path)?;
        w.execute_batch(
            "CREATE TABLE IF NOT EXISTS received (node TEXT NOT NULL, log TEXT NOT NULL, seq INTEGER NOT NULL, PRIMARY KEY (node, log));
             CREATE TABLE IF NOT EXISTS rule_state (name TEXT PRIMARY KEY, last_run INTEGER NOT NULL, mark INTEGER NOT NULL, error TEXT, fired INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE IF NOT EXISTS rule_keys (rule TEXT NOT NULL, key TEXT NOT NULL, last INTEGER NOT NULL, count INTEGER NOT NULL, PRIMARY KEY (rule, key));
             CREATE TABLE IF NOT EXISTS ban_history (addr TEXT PRIMARY KEY, times INTEGER NOT NULL, last INTEGER NOT NULL);",
        )
        .map_err(|e| e.to_string())?;
        for (name, cols) in schemas() {
            let defs: Vec<String> = cols.iter().map(|(c, t)| format!("\"{c}\" {}", t.sql())).collect();
            w.execute_batch(&format!("CREATE TABLE IF NOT EXISTS \"ds_{name}\" ({}); CREATE INDEX IF NOT EXISTS \"ds_{name}_time\" ON \"ds_{name}\" (\"_time\");", defs.join(", ")))
                .map_err(|e| e.to_string())?;
            // columns added since the table was made
            let have: Vec<String> = {
                let mut st = w.prepare(&format!("PRAGMA table_info(\"ds_{name}\")")).map_err(|e| e.to_string())?;
                let names = st.query_map([], |r| r.get::<_, String>(1)).map_err(|e| e.to_string())?;
                names.filter_map(Result::ok).collect()
            };
            for (c, t) in cols {
                if !have.contains(c) {
                    w.execute_batch(&format!("ALTER TABLE \"ds_{name}\" ADD COLUMN \"{c}\" {}", t.sql())).map_err(|e| e.to_string())?;
                }
            }
        }
        for (ds, col) in INDEXES {
            w.execute_batch(&format!("CREATE INDEX IF NOT EXISTS \"ds_{ds}_{col}\" ON \"ds_{ds}\" (\"{col}\", \"_time\")")).map_err(|e| e.to_string())?;
        }
        let r = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|e| e.to_string())?;
        r.execute_batch("PRAGMA query_only=1; PRAGMA busy_timeout=5000;").map_err(|e| e.to_string())?;
        ql::register(&r).map_err(|e| e.to_string())?;
        Ok(Store { w: Mutex::new(w), r: Mutex::new(r) })
    }

    /// What has come from `node`: the last seq of each log.
    pub fn received(&self, node: &str) -> BTreeMap<String, u64> {
        let w = self.w.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut st) = w.prepare("SELECT log, seq FROM received WHERE node = ?1") else { return BTreeMap::new() };
        st.query_map([node], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64))).map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default()
    }

    /// Starts `node`'s `logs` over (its outbox was made anew): what comes next is new.
    pub fn reset(&self, node: &str, logs: &[String]) {
        let w = self.w.lock().unwrap_or_else(|e| e.into_inner());
        for l in logs {
            let _ = w.execute("DELETE FROM received WHERE node = ?1 AND log = ?2", rusqlite::params![node, l]);
        }
    }

    /// Keeps the lines of the node `node` (its id; `label`: its name, for `_node`) that are new
    /// (seq above what came before, per log); answers what has come from it now. Lines of a log
    /// that is no dataset are counted as come and dropped.
    pub fn ingest(&self, node: &str, label: &str, lines: &[Line]) -> Result<BTreeMap<String, u64>, String> {
        let now = now_ms() as i64;
        let mut w = self.w.lock().unwrap_or_else(|e| e.into_inner());
        let tx = w.transaction().map_err(|e| e.to_string())?;
        {
            let mut at: BTreeMap<String, u64> = {
                let mut st = tx.prepare("SELECT log, seq FROM received WHERE node = ?1").map_err(|e| e.to_string())?;
                let it = st.query_map([node], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64))).map_err(|e| e.to_string())?;
                it.filter_map(Result::ok).collect()
            };
            let mut inserts: BTreeMap<&str, rusqlite::Statement<'_>> = BTreeMap::new();
            // a line of a session without its user's name: the name its sign-in gave (when that
            // came already; the chain finds it by the session anyway)
            let mut names: BTreeMap<String, Option<String>> = BTreeMap::new();
            for l in lines {
                let last = at.get(&l.log).copied().unwrap_or(0);
                if l.seq <= last {
                    continue;
                }
                at.insert(l.log.clone(), l.seq);
                let Some(cols) = schemas().get(&l.log) else { continue };
                if !inserts.contains_key(l.log.as_str()) {
                    let names: Vec<String> = cols.iter().map(|(c, _)| format!("\"{c}\"")).collect();
                    let marks: Vec<String> = (1..=cols.len()).map(|i| format!("?{i}")).collect();
                    let st = tx.prepare(&format!("INSERT INTO \"ds_{}\" ({}) VALUES ({})", l.log, names.join(", "), marks.join(", "))).map_err(|e| e.to_string())?;
                    let key: &str = schemas().get_key_value(&l.log).map(|(k, _)| k.as_str()).unwrap_or("");
                    inserts.insert(key, st);
                }
                let raw = l.event.to_string();
                let mut vals: Vec<rusqlite::types::Value> = cols
                    .iter()
                    .map(|(c, t)| match c.as_str() {
                        "_time" => rusqlite::types::Value::Integer(l.time as i64),
                        "_node" => rusqlite::types::Value::Text(label.to_string()),
                        "_ingested" => rusqlite::types::Value::Integer(now),
                        "_raw" => rusqlite::types::Value::Text(raw.clone()),
                        other => col_value(l.event.get(other), *t),
                    })
                    .collect();
                if matches!(l.log.as_str(), "http" | "actions" | "files") {
                    let ui = cols.iter().position(|(c, _)| c == "user");
                    let sid = l.event.get("sid").and_then(Value::as_str).filter(|s| !s.is_empty());
                    if let (Some(ui), Some(sid)) = (ui, sid) {
                        if matches!(vals[ui], rusqlite::types::Value::Null) {
                            let name = names
                                .entry(sid.to_string())
                                .or_insert_with(|| tx.query_row("SELECT name FROM ds_auth WHERE sid = ?1 AND event = 'sign_in' LIMIT 1", [sid], |r| r.get::<_, Option<String>>(0)).ok().flatten())
                                .clone();
                            if let Some(n) = name {
                                vals[ui] = rusqlite::types::Value::Text(n);
                            }
                        }
                    }
                }
                let st = inserts.get_mut(l.log.as_str()).expect("prepared");
                st.execute(rusqlite::params_from_iter(vals.iter())).map_err(|e| e.to_string())?;
            }
            drop(inserts);
            for (log, seq) in &at {
                tx.execute("INSERT INTO received (node, log, seq) VALUES (?1, ?2, ?3) ON CONFLICT (node, log) DO UPDATE SET seq = excluded.seq", rusqlite::params![node, log, *seq as i64])
                    .map_err(|e| e.to_string())?;
            }
            tx.commit().map_err(|e| e.to_string())?;
            Ok(at)
        }
    }

    /// Rows the authority writes itself (alerts, bans): no seq, no dedupe.
    pub fn insert(&self, log: &str, label: &str, rows: &[(u64, Value)]) -> Result<(), String> {
        let Some(cols) = schemas().get(log) else { return Err(format!("no dataset {log}")) };
        if rows.is_empty() {
            return Ok(());
        }
        let now = now_ms() as i64;
        let mut w = self.w.lock().unwrap_or_else(|e| e.into_inner());
        let tx = w.transaction().map_err(|e| e.to_string())?;
        {
            let names: Vec<String> = cols.iter().map(|(c, _)| format!("\"{c}\"")).collect();
            let marks: Vec<String> = (1..=cols.len()).map(|i| format!("?{i}")).collect();
            let mut st = tx.prepare(&format!("INSERT INTO \"ds_{log}\" ({}) VALUES ({})", names.join(", "), marks.join(", "))).map_err(|e| e.to_string())?;
            for (time, ev) in rows {
                let raw = ev.to_string();
                let vals: Vec<rusqlite::types::Value> = cols
                    .iter()
                    .map(|(c, t)| match c.as_str() {
                        "_time" => rusqlite::types::Value::Integer(*time as i64),
                        "_node" => rusqlite::types::Value::Text(label.to_string()),
                        "_ingested" => rusqlite::types::Value::Integer(now),
                        "_raw" => rusqlite::types::Value::Text(raw.clone()),
                        other => col_value(ev.get(other), *t),
                    })
                    .collect();
                st.execute(rusqlite::params_from_iter(vals.iter())).map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())
    }

    /// A rule's last run and mark (what arrived up to then), when it is due (`every` ms after
    /// the last run); a rule never run: (0, now - window).
    pub fn rule_due(&self, name: &str, every: u64, window: u64, now: u64) -> Option<(u64, u64)> {
        let w = self.w.lock().unwrap_or_else(|e| e.into_inner());
        let r: Option<(i64, i64)> = w.query_row("SELECT last_run, mark FROM rule_state WHERE name = ?1", [name], |r| Ok((r.get(0)?, r.get(1)?))).ok();
        match r {
            None => Some((0, now.saturating_sub(window))),
            Some((last, mark)) if now >= last as u64 + every => Some((last as u64, (mark as u64).max(now.saturating_sub(window)))),
            Some(_) => None,
        }
    }

    pub fn rule_ran(&self, name: &str, now: u64, mark: u64, error: Option<&str>, fired: u64) {
        let w = self.w.lock().unwrap_or_else(|e| e.into_inner());
        let _ = w.execute(
            "INSERT INTO rule_state (name, last_run, mark, error, fired) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (name) DO UPDATE SET last_run = excluded.last_run, mark = excluded.mark, error = excluded.error, fired = rule_state.fired + excluded.fired",
            rusqlite::params![name, now as i64, mark as i64, error, fired as i64],
        );
    }

    /// Whether a firing of `rule` for `key` is a new alert (none within `suppress` ms); a repeat
    /// is counted.
    pub fn fire_key(&self, rule: &str, key: &str, suppress: u64, now: u64) -> bool {
        let w = self.w.lock().unwrap_or_else(|e| e.into_inner());
        let last: Option<i64> = w.query_row("SELECT last FROM rule_keys WHERE rule = ?1 AND key = ?2", [rule, key], |r| r.get(0)).ok();
        let fresh = last.is_none_or(|l| now >= l as u64 + suppress);
        if fresh {
            let _ = w.execute(
                "INSERT INTO rule_keys (rule, key, last, count) VALUES (?1, ?2, ?3, 1) ON CONFLICT (rule, key) DO UPDATE SET last = excluded.last, count = 1",
                rusqlite::params![rule, key, now as i64],
            );
        } else {
            let _ = w.execute("UPDATE rule_keys SET count = count + 1 WHERE rule = ?1 AND key = ?2", [rule, key]);
        }
        // keys long past their suppression: gone
        let _ = w.execute("DELETE FROM rule_keys WHERE last < ?1", [now as i64 - 400 * 86_400_000]);
        fresh
    }

    /// The next ban of `addr`: how many times it has been banned with this one.
    pub fn next_ban(&self, addr: &str, now: u64) -> u32 {
        let w = self.w.lock().unwrap_or_else(|e| e.into_inner());
        let times: i64 = w.query_row("SELECT times FROM ban_history WHERE addr = ?1", [addr], |r| r.get(0)).unwrap_or(0) + 1;
        let _ = w.execute(
            "INSERT INTO ban_history (addr, times, last) VALUES (?1, ?2, ?3) ON CONFLICT (addr) DO UPDATE SET times = excluded.times, last = excluded.last",
            rusqlite::params![addr, times, now as i64],
        );
        times as u32
    }

    /// Every rule's last run, error and alerts.
    pub fn rule_states(&self) -> Value {
        let w = self.w.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut st) = w.prepare("SELECT name, last_run, error, fired FROM rule_state") else { return Value::Null };
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, json!({ "last_run": r.get::<_, i64>(1)?, "error": r.get::<_, Option<String>>(2)?, "fired": r.get::<_, i64>(3)? }))));
        rows.map(|it| Value::Object(it.filter_map(Result::ok).collect())).unwrap_or(Value::Null)
    }

    /// Drops lines older than their dataset keeps them (days), in batches; how many went.
    pub fn prune(&self, keep_days: &BTreeMap<String, u64>) -> usize {
        let now = now_ms() as i64;
        let w = self.w.lock().unwrap_or_else(|e| e.into_inner());
        let mut n = 0;
        for name in schemas().keys() {
            let days = keep_days.get(name).copied().unwrap_or(365).max(1) as i64;
            let before = now - days * 86_400_000;
            n += w.execute(&format!("DELETE FROM \"ds_{name}\" WHERE \"_time\" < ?1"), [before]).unwrap_or(0);
        }
        n
    }

    /// A query over the range (ms): {kind, columns, rows, ms, sql}.
    pub fn query(&self, text: &str, from: i64, to: i64, limit: usize) -> Result<Value, String> {
        let range = ql::Range { from, to, now: now_ms() as i64, ingested: None };
        let c = ql::compile(text, schemas(), range, limit.clamp(1, 10_000))?;
        let t = std::time::Instant::now();
        let r = self.r.lock().unwrap_or_else(|e| e.into_inner());
        let rows = ql::run(&r, &c, std::time::Duration::from_secs(30))?;
        Ok(json!({ "kind": c.kind, "columns": c.columns, "rows": rows, "ms": t.elapsed().as_millis() as u64 }))
    }

    /// The rows an event rule sees: matching lines that arrived in (after, upto] (ms).
    pub fn query_arrived(&self, text: &str, from: i64, after: i64, upto: i64, limit: usize) -> Result<(Vec<String>, Vec<Vec<Value>>), String> {
        let range = ql::Range { from, to: upto + 1, now: now_ms() as i64, ingested: Some((after, upto)) };
        let c = ql::compile(text, schemas(), range, limit)?;
        let r = self.r.lock().unwrap_or_else(|e| e.into_inner());
        Ok((c.columns.clone(), ql::run(&r, &c, std::time::Duration::from_secs(30))?))
    }

    /// The users dataset made again from `rows` (each a JSON object of its columns).
    pub fn replace_users(&self, rows: &[Value]) -> Result<(), String> {
        let cols = schemas().get("users").ok_or("no users dataset")?;
        let now = now_ms() as i64;
        let mut w = self.w.lock().unwrap_or_else(|e| e.into_inner());
        let tx = w.transaction().map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM ds_users", []).map_err(|e| e.to_string())?;
        {
            let names: Vec<String> = cols.iter().map(|(c, _)| format!("\"{c}\"")).collect();
            let marks: Vec<String> = (1..=cols.len()).map(|i| format!("?{i}")).collect();
            let mut st = tx.prepare(&format!("INSERT INTO ds_users ({}) VALUES ({})", names.join(", "), marks.join(", "))).map_err(|e| e.to_string())?;
            for r in rows {
                let raw = r.to_string();
                let vals: Vec<rusqlite::types::Value> = cols
                    .iter()
                    .map(|(c, t)| match c.as_str() {
                        "_time" | "_ingested" => rusqlite::types::Value::Integer(now),
                        "_node" => rusqlite::types::Value::Text(String::new()),
                        "_raw" => rusqlite::types::Value::Text(raw.clone()),
                        other => col_value(r.get(other), *t),
                    })
                    .collect();
                st.execute(rusqlite::params_from_iter(vals.iter())).map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())
    }

    /// When each user last signed in (ms), from the auth lines kept.
    pub fn last_sign_ins(&self) -> BTreeMap<String, i64> {
        let r = self.r.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut st) = r.prepare("SELECT user, max(\"_time\") FROM ds_auth WHERE event = 'sign_in' AND user IS NOT NULL GROUP BY user") else { return BTreeMap::new() };
        st.query_map([], |x| Ok((x.get::<_, String>(0)?, x.get::<_, i64>(1)?))).map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default()
    }

    /// Whether the users dataset was made within `ms`.
    pub fn users_fresh(&self, ms: i64) -> bool {
        let r = self.r.lock().unwrap_or_else(|e| e.into_inner());
        let at: Option<i64> = r.query_row("SELECT max(\"_ingested\") FROM ds_users", [], |x| x.get(0)).ok().flatten();
        at.is_some_and(|t| now_ms() as i64 - t < ms)
    }

    /// Everything one session did (admin → query → chain), as lines of each dataset: its sign-in
    /// and end (auth), administration, files, actions, requests (the latest up to CHAIN_ROWS of
    /// each), every address it came from with counts, the other programs it signed in to (OIDC
    /// grants) with what their tokens did, and the user's other sign-ins around then.
    pub fn chain(&self, sid: &str) -> Result<Value, String> {
        if sid.is_empty() || sid.len() > 64 || !sid.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err("a session id is letters and digits".into());
        }
        let r = self.r.lock().unwrap_or_else(|e| e.into_inner());
        let rows = |sql: &str, params: &[&dyn rusqlite::ToSql]| -> Result<Vec<Value>, String> {
            let mut st = r.prepare(sql).map_err(|e| e.to_string())?;
            let names: Vec<String> = st.column_names().into_iter().map(|c| c.to_string()).collect();
            let it = st
                .query_map(params, |x| {
                    let mut m = serde_json::Map::new();
                    for (i, n) in names.iter().enumerate() {
                        let v = match x.get_ref(i)? {
                            rusqlite::types::ValueRef::Null => Value::Null,
                            rusqlite::types::ValueRef::Integer(n) => Value::from(n),
                            rusqlite::types::ValueRef::Real(f) => Value::from(f),
                            rusqlite::types::ValueRef::Text(t) | rusqlite::types::ValueRef::Blob(t) => Value::from(String::from_utf8_lossy(t).into_owned()),
                        };
                        m.insert(n.clone(), v);
                    }
                    Ok(Value::Object(m))
                })
                .map_err(|e| e.to_string())?;
            Ok(it.filter_map(Result::ok).collect())
        };
        let n = CHAIN_ROWS as i64;
        let auth = rows(
            "SELECT \"_time\", \"_node\", event, user, name, actor_name, sid, addr, why, ended, factors, \"_raw\" FROM ds_auth WHERE sid = ?1 OR ended = ?1 ORDER BY \"_time\" LIMIT ?2",
            &[&sid, &n],
        )?;
        let admin = rows("SELECT \"_time\", \"_node\", event, actor_name, addr, target, \"_raw\" FROM ds_admin WHERE sid = ?1 ORDER BY \"_time\" DESC LIMIT ?2", &[&sid, &n])?;
        let files = rows("SELECT \"_time\", \"_node\", op, user, path, \"to\", bytes, how, client, saves, secs FROM ds_files WHERE sid = ?1 ORDER BY \"_time\" DESC LIMIT ?2", &[&sid, &n])?;
        let actions = rows("SELECT \"_time\", \"_node\", event, app, user, client, target, detail, ref, ua FROM ds_actions WHERE sid = ?1 ORDER BY \"_time\" DESC LIMIT ?2", &[&sid, &n])?;
        let http = rows(
            "SELECT \"_time\", \"_node\", front, host, client, method, path, query, status, bytes, ms, ua FROM ds_http WHERE sid = ?1 ORDER BY \"_time\" DESC LIMIT ?2",
            &[&sid, &n],
        )?;
        // every address, with what came from it (all of them, not only the latest lines)
        let addrs = rows(
            "SELECT client AS addr, 'http' AS kind, count(*) AS n, min(\"_time\") AS first, max(\"_time\") AS last,
                    sum(status >= 400) AS failed, count(DISTINCT ua) AS uas, max(ua) AS ua FROM ds_http WHERE sid = ?1 AND client IS NOT NULL GROUP BY client
             UNION ALL SELECT client, 'files', count(*), min(\"_time\"), max(\"_time\"), 0, 0, NULL FROM ds_files WHERE sid = ?1 AND client IS NOT NULL GROUP BY client
             UNION ALL SELECT client, 'actions', count(*), min(\"_time\"), max(\"_time\"), 0, 0, NULL FROM ds_actions WHERE sid = ?1 AND client IS NOT NULL GROUP BY client
             UNION ALL SELECT addr, 'admin', count(*), min(\"_time\"), max(\"_time\"), 0, 0, NULL FROM ds_admin WHERE sid = ?1 AND addr IS NOT NULL AND addr != '' GROUP BY addr
             UNION ALL SELECT addr, 'auth', count(*), min(\"_time\"), max(\"_time\"), 0, 0, NULL FROM ds_auth WHERE (sid = ?1 OR ended = ?1) AND addr IS NOT NULL AND addr != '' GROUP BY addr",
            &[&sid],
        )?;
        let counts = rows(
            "SELECT 'http' AS kind, count(*) AS n FROM ds_http WHERE sid = ?1 UNION ALL SELECT 'files', count(*) FROM ds_files WHERE sid = ?1
             UNION ALL SELECT 'actions', count(*) FROM ds_actions WHERE sid = ?1 UNION ALL SELECT 'admin', count(*) FROM ds_admin WHERE sid = ?1",
            &[&sid],
        )?;
        // other programs this session signed in to (OIDC), and everything their grants did since
        let grants = rows("SELECT DISTINCT ref FROM ds_actions WHERE sid = ?1 AND app = 'oidc' AND ref IS NOT NULL LIMIT 200", &[&sid])?;
        let mut tokens = Vec::new();
        for g in grants.iter().filter_map(|g| g["ref"].as_str()) {
            tokens.extend(rows(
                "SELECT \"_time\", \"_node\", event, app, user, sid, client, target, detail, ref, ua FROM ds_actions WHERE ref = ?1 AND (sid IS NULL OR sid != ?2) ORDER BY \"_time\" LIMIT ?3",
                &[&g, &sid, &n],
            )?);
        }
        // the user's other sign-ins within a week each side
        let who = auth.iter().find(|x| x["event"] == "sign_in").map(|x| (x["user"].as_str().unwrap_or("").to_string(), x["_time"].as_i64().unwrap_or(0)));
        let others = match &who {
            Some((u, t)) if !u.is_empty() => rows(
                "SELECT \"_time\", \"_node\", sid, addr, factors FROM ds_auth WHERE event = 'sign_in' AND user = ?1 AND sid != ?2 AND \"_time\" BETWEEN ?3 AND ?4 ORDER BY \"_time\" DESC LIMIT 50",
                &[u, &sid, &(t - 7 * 86_400_000), &(t + 7 * 86_400_000)],
            )?,
            _ => Vec::new(),
        };
        Ok(json!({
            "sid": sid, "auth": auth, "admin": admin, "files": files, "actions": actions, "http": http, "addrs": addrs,
            "counts": counts, "tokens": tokens, "others": others, "limit": CHAIN_ROWS,
        }))
    }

    /// What `field` of `dataset` holds in the range, the most common first (the query page's
    /// suggestions): at most `limit` values starting with `prefix` (any case).
    pub fn values(&self, dataset: &str, field: &str, prefix: &str, from: i64, to: i64, limit: usize) -> Result<Vec<(String, i64)>, String> {
        let cols = schemas().get(dataset).ok_or_else(|| format!("no dataset {dataset}"))?;
        let (_, t) = cols.iter().find(|(c, _)| c == field).ok_or_else(|| format!("{dataset} has no field {field}"))?;
        if field == "_raw" || *t == ColType::Time {
            return Ok(Vec::new());
        }
        let cond = if ql::TIMELESS.contains(&dataset) { "1".to_string() } else { format!("\"_time\" >= {from} AND \"_time\" < {to}") };
        // the newest 50 000 lines of the range at most: a hint, not a count of everything
        let sql = format!(
            "SELECT v, count(*) AS n FROM (SELECT CAST(\"{field}\" AS TEXT) AS v FROM \"ds_{dataset}\" WHERE {cond} ORDER BY \"_time\" DESC LIMIT 50000)
             WHERE v IS NOT NULL AND v != '' AND lower(v) LIKE ?1 ESCAPE '\\' GROUP BY v ORDER BY n DESC, v LIMIT ?2"
        );
        let like = format!("{}%", prefix.to_lowercase().replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        let r = self.r.lock().unwrap_or_else(|e| e.into_inner());
        let mut st = r.prepare(&sql).map_err(|e| e.to_string())?;
        let it = st.query_map(rusqlite::params![like, limit as i64], |x| Ok((x.get::<_, String>(0)?, x.get::<_, i64>(1)?))).map_err(|e| e.to_string())?;
        Ok(it.filter_map(Result::ok).collect())
    }

    /// Per dataset: rows, the oldest and newest time.
    pub fn sizes(&self) -> Value {
        let r = self.r.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = serde_json::Map::new();
        for name in schemas().keys() {
            let v = r
                .query_row(&format!("SELECT count(*), min(\"_time\"), max(\"_time\") FROM \"ds_{name}\""), [], |x| Ok(json!({ "rows": x.get::<_, i64>(0)?, "oldest": x.get::<_, Option<i64>>(1)?, "newest": x.get::<_, Option<i64>>(2)? })))
                .unwrap_or(Value::Null);
            out.insert(name.clone(), v);
        }
        Value::Object(out)
    }

    /// The columns of every dataset, for the page's help.
    pub fn describe() -> Value {
        schemas()
            .iter()
            .map(|(n, cols)| (n.clone(), Value::from(cols.iter().map(|(c, t)| json!({ "name": c, "type": format!("{t:?}").to_lowercase() })).collect::<Vec<_>>())))
            .collect::<serde_json::Map<_, _>>()
            .into()
    }
}

// ---- the outbox: http and files lines on the node that saw them -------------------------

/// What a node keeps of its own http and files lines until the authority has them (and its
/// retention after that).
pub struct Outbox {
    db: Mutex<Connection>,
}

impl Outbox {
    pub fn open(dir: &Path) -> Result<Outbox, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let c = open_rw(&dir.join("outbox.db"))?;
        c.execute_batch(
            "CREATE TABLE IF NOT EXISTS lines (seq INTEGER PRIMARY KEY AUTOINCREMENT, log TEXT NOT NULL, time INTEGER NOT NULL, event TEXT NOT NULL);
             CREATE INDEX IF NOT EXISTS lines_log ON lines (log, seq);
             CREATE INDEX IF NOT EXISTS lines_time ON lines (time);",
        )
        .map_err(|e| e.to_string())?;
        Ok(Outbox { db: Mutex::new(c) })
    }

    pub fn push(&self, items: &[(String, u64, Value)]) -> Result<(), String> {
        let mut c = self.db.lock().unwrap_or_else(|e| e.into_inner());
        let tx = c.transaction().map_err(|e| e.to_string())?;
        {
            let mut st = tx.prepare("INSERT INTO lines (log, time, event) VALUES (?1, ?2, ?3)").map_err(|e| e.to_string())?;
            for (log, time, ev) in items {
                st.execute(rusqlite::params![log, *time as i64, ev.to_string()]).map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())
    }

    /// Up to `limit` lines of `log` after seq `after`.
    pub fn read(&self, log: &str, after: u64, limit: usize) -> Vec<Line> {
        let c = self.db.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut st) = c.prepare("SELECT seq, time, event FROM lines WHERE log = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3") else { return vec![] };
        st.query_map(rusqlite::params![log, after as i64, limit as i64], |r| {
            Ok(Line { log: log.to_string(), seq: r.get::<_, i64>(0)? as u64, time: r.get::<_, i64>(1)? as u64, event: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or(Value::Null) })
        })
        .map(|it| it.filter_map(Result::ok).collect())
        .unwrap_or_default()
    }

    /// The last seq of `log` (0: none).
    pub fn head(&self, log: &str) -> u64 {
        let c = self.db.lock().unwrap_or_else(|e| e.into_inner());
        c.query_row("SELECT coalesce(max(seq), 0) FROM lines WHERE log = ?1", [log], |r| r.get::<_, i64>(0)).map(|x| x as u64).unwrap_or(0)
    }

    /// Drops `log`'s lines older than `before` (ms) that the authority has (seq ≤ `sent`).
    pub fn prune(&self, log: &str, before: u64, sent: u64) -> usize {
        let c = self.db.lock().unwrap_or_else(|e| e.into_inner());
        c.execute("DELETE FROM lines WHERE log = ?1 AND time < ?2 AND seq <= ?3", rusqlite::params![log, before as i64, sent as i64]).unwrap_or(0)
    }
}

// ---- recording: what request handlers and file code call --------------------------------

/// The level each log is written at: 0 off, 1 minimal, 2 standard, 3 detailed (audit::Verbosity's
/// order without debug). The node sets them from the cluster's settings.
static HTTP_LEVEL: AtomicU8 = AtomicU8::new(0);
static FILES_LEVEL: AtomicU8 = AtomicU8::new(0);
/// Stalwart's logs (maillog.rs): audit::MailLogLevel as a number, 0 off … 3 trace.
static MAIL_LEVEL: AtomicU8 = AtomicU8::new(0);
/// Lines dropped because the outbox could not keep up.
pub static DROPPED: AtomicU64 = AtomicU64::new(0);
static SINK: OnceLock<mpsc::SyncSender<(String, u64, Value)>> = OnceLock::new();
static OUTBOX: OnceLock<std::sync::Arc<Outbox>> = OnceLock::new();

pub fn set_levels(http: u8, files: u8) {
    HTTP_LEVEL.store(http, Ordering::Relaxed);
    FILES_LEVEL.store(files, Ordering::Relaxed);
}

/// Round 47: lines of restricted (bit 2) and confidential (bit 3) items written whatever the files
/// log's level (log settings: "every open of …"); both until the settings say otherwise.
static CLASSIFIED: AtomicU8 = AtomicU8::new(0b1100);

pub fn set_classified(restricted: bool, confidential: bool) {
    CLASSIFIED.store(((restricted as u8) << 2) | ((confidential as u8) << 3), Ordering::Relaxed);
}

/// Whether a line about an item of classification `class` (classes.rs) is written at any level.
pub fn classified_always(class: u8) -> bool {
    (2..=3).contains(&class) && CLASSIFIED.load(Ordering::Relaxed) & (1 << class) != 0 && SINK.get().is_some()
}

/// A line of `log` at `level`, or of a classified item that is written whatever the level.
pub fn record_classified(log: &str, level: u8, event: Value, class: u8) {
    if !on(log, level) && !classified_always(class) {
        return;
    }
    if let Some(s) = SINK.get() {
        if s.try_send((log.to_string(), now_ms(), event)).is_err() {
            DROPPED.fetch_add(1, Ordering::Relaxed);
        }
    }
}

pub fn set_mail_level(level: u8) {
    MAIL_LEVEL.store(level, Ordering::Relaxed);
}

/// Whether `log` is written at `level` (http; files and actions at the files log's; mail_* at
/// the mail logs' level; others: no).
pub fn on(log: &str, level: u8) -> bool {
    let l = match log {
        "http" => HTTP_LEVEL.load(Ordering::Relaxed),
        "files" | "actions" => FILES_LEVEL.load(Ordering::Relaxed),
        "mail_auth" | "mail_msg" | "mail_access" => MAIL_LEVEL.load(Ordering::Relaxed),
        _ => 0,
    };
    SINK.get().is_some() && l > 0 && l >= level
}

/// A line of `log` (http, files) at `level`, if that log is written at it; never waits.
pub fn record(log: &str, level: u8, event: Value) {
    record_at(log, level, now_ms(), event)
}

/// A line that happened at `time` (ms; Stalwart's events come a little later).
pub fn record_at(log: &str, level: u8, time: u64, event: Value) {
    if !on(log, level) {
        return;
    }
    if let Some(s) = SINK.get() {
        if s.try_send((log.to_string(), time, event)).is_err() {
            DROPPED.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// The node's outbox, its writer started on first use.
pub fn outbox(dir: &Path) -> Result<std::sync::Arc<Outbox>, String> {
    if let Some(o) = OUTBOX.get() {
        return Ok(o.clone());
    }
    let o = std::sync::Arc::new(Outbox::open(dir)?);
    let o = OUTBOX.get_or_init(|| o).clone();
    let (tx, rx) = mpsc::sync_channel::<(String, u64, Value)>(20_000);
    if SINK.set(tx).is_ok() {
        let w = o.clone();
        std::thread::Builder::new()
            .name("logs-outbox".into())
            .spawn(move || {
                while let Ok(first) = rx.recv() {
                    let mut batch = vec![first];
                    while batch.len() < 1000 {
                        match rx.recv_timeout(std::time::Duration::from_millis(200)) {
                            Ok(x) => batch.push(x),
                            Err(_) => break,
                        }
                    }
                    if let Err(e) = w.push(&batch) {
                        DROPPED.fetch_add(batch.len() as u64, Ordering::Relaxed);
                        eprintln!("logs outbox: {e}");
                    }
                }
            })
            .map_err(|e| e.to_string())?;
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(log: &str, seq: u64, time: u64, ev: Value) -> Line {
        Line { log: log.into(), seq, time, event: ev }
    }

    #[test]
    fn ingest_once_and_query() {
        let dir = std::env::temp_dir().join(format!("osada-logstore-{}-{}", std::process::id(), now_ms()));
        let s = Store::open(&dir).unwrap();
        let t = now_ms();
        let lines = vec![
            line("http", 1, t - 3000, json!({ "client": "203.0.113.5", "path": "/.env", "status": 404, "bytes": 10, "ms": 1.5, "host": "shelf.example.org" })),
            line("http", 2, t - 2000, json!({ "client": "203.0.113.5", "path": "/wp-login.php", "status": "404" })),
            line("auth", 7, t - 1000, json!({ "event": "sign_in_failed", "name": "x", "addr": "203.0.113.5", "why": "wrong password" })),
            line("nothing", 1, t, json!({})),
        ];
        let at = s.ingest("id-1", "mail-1", &lines).unwrap();
        assert_eq!(at.get("http"), Some(&2));
        assert_eq!(at.get("auth"), Some(&7));
        // again, and one more: only the new one is kept
        let mut more = lines.clone();
        more.push(line("http", 3, t - 500, json!({ "client": "192.168.1.20", "path": "/", "status": 200 })));
        s.ingest("id-1", "mail-1", &more).unwrap();
        // the same seqs from another node are its own
        s.ingest("id-2", "node-x", &lines[..1]).unwrap();
        let v = s.query("dataset = http | stats count() as n by _node | sort _node", t as i64 - 60_000, t as i64 + 1000, 100).unwrap();
        assert_eq!(v["rows"], json!([["mail-1", 3], ["node-x", 1]]));
        let v = s.query("dataset = http | filter status = 404 and client insubnet \"203.0.113.0/24\" | stats count() as n, values(path) as p by client", t as i64 - 60_000, t as i64 + 1000, 100).unwrap();
        assert_eq!(v["rows"][0][1], json!(3));
        let v = s.query("dataset = auth | fields addr, why", t as i64 - 60_000, t as i64 + 1000, 100).unwrap();
        assert_eq!(v["rows"], json!([["203.0.113.5", "wrong password"]]));
        assert_eq!(s.received("id-1").get("http"), Some(&3));
        // a node whose outbox began anew: its seq 1 is new again
        s.reset("id-2", &["http".to_string()]);
        s.ingest("id-2", "node-x", &lines[..1]).unwrap();
        // what arrived after a moment, as an event rule sees it
        let (_, rows) = s.query_arrived("dataset = auth", t as i64 - 60_000, 0, now_ms() as i64 + 1, 100).unwrap();
        assert_eq!(rows.len(), 1);
        // writing through the query connection is refused
        assert!(s.r.lock().unwrap().execute("DELETE FROM ds_http", []).is_err());
        assert_eq!(s.sizes()["http"]["rows"], json!(5));
        // pruning keeps what is young
        assert_eq!(s.prune(&BTreeMap::new()), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_sessions_chain_and_suggestions() {
        let dir = std::env::temp_dir().join(format!("osada-chain-{}-{}", std::process::id(), now_ms()));
        let s = Store::open(&dir).unwrap();
        let t = now_ms();
        let sid = "0123456789abcdef0123456789abcdef";
        s.ingest("home", "home", &[line("auth", 1, t - 9000, json!({ "event": "sign_in", "sid": sid, "user": "u1", "name": "anna", "addr": "192.168.1.20", "factors": ["pwd", "otp"] }))]).unwrap();
        s.ingest(
            "edge",
            "mail-1",
            &[
                line("http", 1, t - 8000, json!({ "client": "203.0.113.5", "path": "/api/signin", "status": 200, "sid": sid, "ua": "Firefox" })),
                line("http", 2, t - 7000, json!({ "client": "198.51.100.7", "path": "/api/ls/home", "status": 200, "sid": sid, "ua": "curl" })),
                line("http", 3, t - 6000, json!({ "client": "198.51.100.7", "path": "/x", "status": 404 })),
            ],
        )
        .unwrap();
        s.ingest("home", "home", &[line("files", 1, t - 5000, json!({ "op": "open", "user": "anna", "path": "/a.md", "sid": sid, "client": "198.51.100.7" }))]).unwrap();
        s.ingest(
            "home",
            "home",
            &[
                line("actions", 1, t - 4000, json!({ "event": "oidc_signin", "app": "oidc", "sid": sid, "target": "maildot", "ref": "g1" })),
                line("actions", 2, t - 3000, json!({ "event": "oidc_tokens", "app": "oidc", "target": "maildot", "ref": "g1", "client": "10.0.0.9" })),
                line("actions", 3, t - 2000, json!({ "event": "chat_message", "app": "chat", "sid": sid, "target": "kitchen" })),
            ],
        )
        .unwrap();
        // http lines of the session got the user's name from its sign-in
        let v = s.query("dataset = http | filter sid = \"0123456789abcdef0123456789abcdef\" | stats count() as n by user", t as i64 - 60_000, t as i64 + 1000, 10).unwrap();
        assert_eq!(v["rows"], json!([["anna", 2]]));
        let c = s.chain(sid).unwrap();
        assert_eq!(c["auth"].as_array().unwrap().len(), 1);
        assert_eq!(c["http"].as_array().unwrap().len(), 2);
        assert_eq!(c["files"][0]["op"], "open");
        assert_eq!(c["actions"].as_array().unwrap().len(), 2);
        // the grant's tokens, redeemed elsewhere, belong to the session too
        assert_eq!(c["tokens"].as_array().unwrap().len(), 1);
        assert_eq!(c["tokens"][0]["client"], "10.0.0.9");
        let addrs: std::collections::BTreeSet<&str> = c["addrs"].as_array().unwrap().iter().filter_map(|a| a["addr"].as_str()).collect();
        assert_eq!(addrs, ["192.168.1.20", "198.51.100.7", "203.0.113.5"].into_iter().collect());
        assert!(s.chain("x'; DROP").is_err());
        // suggestions: the commonest first, by prefix, any case
        let v = s.values("http", "path", "/API", t as i64 - 60_000, t as i64 + 1000, 10).unwrap();
        assert_eq!(v.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["/api/ls/home", "/api/signin"]);
        assert!(s.values("http", "nope", "", 0, 1, 10).is_err());
        // the users dataset: no time range
        s.replace_users(&[json!({ "name": "anna", "factors": "password, TOTP", "password_days": 400 })]).unwrap();
        let v = s.query("dataset = users | filter password_days > 365 | fields name, factors", 0, 1, 10).unwrap();
        assert_eq!(v["rows"], json!([["anna", "password, TOTP"]]));
        assert!(s.users_fresh(60_000));
        // every dataset (*) leaves the users out
        let v = s.query("dataset = * | stats count() as n by _dataset | sort _dataset", t as i64 - 60_000, t as i64 + 1000, 100).unwrap();
        assert!(!v["rows"].to_string().contains("users"), "{}", v["rows"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn outbox_reads_in_order_and_prunes_what_was_sent() {
        let dir = std::env::temp_dir().join(format!("osada-outbox-{}-{}", std::process::id(), now_ms()));
        let o = Outbox::open(&dir).unwrap();
        let t = now_ms();
        o.push(&[("http".into(), t - 10_000, json!({ "path": "/a" })), ("files".into(), t - 9_000, json!({ "op": "write" })), ("http".into(), t, json!({ "path": "/b" }))]).unwrap();
        let l = o.read("http", 0, 10);
        assert_eq!(l.iter().map(|x| x.event["path"].as_str().unwrap()).collect::<Vec<_>>(), ["/a", "/b"]);
        assert_eq!(o.read("http", l[0].seq, 10).len(), 1);
        assert_eq!(o.head("http"), l[1].seq);
        // old and sent: gone; old and not sent: kept
        assert_eq!(o.prune("http", t - 1, 0), 0);
        assert_eq!(o.prune("http", t - 1, l[1].seq), 1);
        assert_eq!(o.read("http", 0, 10).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
