//! A home or a group folder kept in a storage group (Round 26, D-R4): its folders and files in a
//! catalog on the node that runs files (`<data>/catalog/<group>.db`, SQLite), each file's content
//! in the group's pieces on its nodes (crate::groups). Every location kept in a group shares the
//! group's catalog, a `root` each (`u:<user>`, `g:<group folder>`).
//!
//! - A file is written whole into the group (stripes, parity, on the nodes) and only then named in
//!   the catalog: a reader sees the old file or the new one, never half of one.
//! - Pieces are counted per node (`pieces`: hash, node, references): one no file names any more is
//!   removed from its node.
//! - The catalog is this node's; copies of it on the group's nodes, and another node taking over,
//!   come next (docs/PLAN-0.2.0.md, Round 26).

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use async_trait::async_trait;
use rusqlite::{Connection, OptionalExtension, params};

use super::{Backend, ByteStream, Entry, FsError, ReadSeek, RelPath, Space};
use crate::groups::{Ctx, Manifest, Reader};

pub struct Catalog {
    conn: Mutex<Connection>,
    pub group: String,
    space: Mutex<Option<(Instant, Space)>>,
}

fn io(e: impl std::fmt::Display) -> FsError {
    FsError::Io(e.to_string())
}

fn now() -> (i64, u32) {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    (d.as_secs() as i64, d.subsec_nanos())
}

impl Catalog {
    /// The group's catalog in `data` (one open per file in this process).
    pub fn open(data: &Path, group: &str) -> Result<Arc<Catalog>, FsError> {
        static OPEN: Mutex<BTreeMap<PathBuf, Arc<Catalog>>> = Mutex::new(BTreeMap::new());
        let dir = data.join("catalog");
        let path = dir.join(format!("{group}.db"));
        let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = open.get(&path) {
            return Ok(c.clone());
        }
        std::fs::create_dir_all(&dir).map_err(io)?;
        let c = Connection::open(&path).map_err(io)?;
        c.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;
             CREATE TABLE IF NOT EXISTS entries (
               root TEXT NOT NULL, path TEXT NOT NULL, parent TEXT NOT NULL, name TEXT NOT NULL,
               is_dir INTEGER NOT NULL, size INTEGER NOT NULL DEFAULT 0, mtime INTEGER NOT NULL, nanos INTEGER NOT NULL DEFAULT 0,
               manifest TEXT, PRIMARY KEY (root, path));
             CREATE INDEX IF NOT EXISTS entries_parent ON entries (root, parent);
             CREATE TABLE IF NOT EXISTS pieces (h TEXT NOT NULL, node TEXT NOT NULL, refs INTEGER NOT NULL, PRIMARY KEY (h, node));",
        )
        .map_err(io)?;
        let cat = Arc::new(Catalog { conn: Mutex::new(c), group: group.into(), space: Mutex::new(None) });
        open.insert(path, cat.clone());
        Ok(cat)
    }

    fn with<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, FsError> {
        let c = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        // more than one files node: what changed goes to the others (repl.rs)
        crate::osada1::repl::capture(&c, &format!("catalog/{}", self.group), f).map_err(io)
    }

    /// The connection itself, nothing recorded (repl.rs: applying, snapshots).
    pub fn raw(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The roots kept here, with their bytes and files.
    pub fn roots(&self) -> Result<Vec<(String, u64, u64)>, FsError> {
        self.with(|c| {
            let mut s = c.prepare("SELECT root, COALESCE(SUM(size), 0), SUM(1 - is_dir) FROM entries GROUP BY root")?;
            let rows = s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64, r.get::<_, i64>(2)? as u64)))?;
            rows.collect()
        })
    }

    /// A root's files for the nightly backup: path, size, mtime, nanos, the content's SHA-256.
    pub fn files_of(&self, root: &str) -> Result<Vec<(String, u64, i64, u32, String)>, FsError> {
        let root = root.to_string();
        self.with(|c| {
            let mut s = c.prepare("SELECT path, size, mtime, nanos, manifest FROM entries WHERE root = ?1 AND is_dir = 0 AND manifest IS NOT NULL")?;
            let rows = s.query_map(params![root], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64, r.get::<_, i64>(2)?, r.get::<_, i64>(3)? as u32, r.get::<_, String>(4)?)))?;
            Ok(rows
                .filter_map(|x| x.ok())
                .filter_map(|(p, size, mtime, nanos, m)| serde_json::from_str::<Manifest>(&m).ok().map(|m| (p, size, mtime, nanos, m.sha256)))
                .collect())
        })
    }

    /// A consistent copy of the catalog into `to` (VACUUM INTO), and whether it changed since `last`
    /// (its data_version and the number of changes).
    pub fn copy_to(&self, to: &Path) -> Result<(), FsError> {
        let _ = std::fs::remove_file(to);
        let to = to.display().to_string();
        self.with(|c| c.execute("VACUUM INTO ?1", [to]).map(|_| ()))
    }

    /// Something that changes whenever the catalog does (to copy it only then).
    pub fn version(&self) -> Result<String, FsError> {
        self.with(|c| {
            c.query_row("SELECT COUNT(*), COALESCE(SUM(size), 0), COALESCE(MAX(mtime), 0), (SELECT COALESCE(SUM(refs), 0) FROM pieces) FROM entries", [], |r| {
                Ok(format!("{}-{}-{}-{}", r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?))
            })
        })
    }

    /// Every manifest (for checks and repair): root, path, manifest.
    pub fn manifests(&self) -> Result<Vec<(String, String, Manifest)>, FsError> {
        self.with(|c| {
            let mut s = c.prepare("SELECT root, path, manifest FROM entries WHERE is_dir = 0 AND manifest IS NOT NULL")?;
            let rows = s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
            Ok(rows.filter_map(|x| x.ok()).filter_map(|(a, b, m)| serde_json::from_str(&m).ok().map(|m| (a, b, m))).collect())
        })
    }

    /// A file's manifest after repair moved some of its pieces (the references follow).
    pub fn replace_manifest(&self, root: &str, path: &str, old: &Manifest, new: &Manifest) -> Result<(), FsError> {
        let js = serde_json::to_string(new).map_err(io)?;
        self.with(|c| {
            let t = c.unchecked_transaction()?;
            let n = t.execute("UPDATE entries SET manifest = ?3 WHERE root = ?1 AND path = ?2", params![root, path, js])?;
            if n == 1 {
                refs(&t, new, 1)?;
                refs(&t, old, -1)?;
                t.execute("DELETE FROM pieces WHERE refs <= 0", [])?;
            }
            t.commit()
        })
    }

    /// Bytes per node that the catalog's files keep (each piece once).
    pub fn by_node(&self) -> Result<BTreeMap<String, u64>, FsError> {
        let mut out = BTreeMap::new();
        for (_, _, m) in self.manifests()? {
            for (n, b) in m.by_node() {
                *out.entry(n.0).or_insert(0) += b;
            }
        }
        Ok(out)
    }
}

/// Counts a manifest's pieces up or down; returns nothing (rows at 0 are removed by the caller).
fn refs(c: &Connection, m: &Manifest, by: i64) -> rusqlite::Result<()> {
    for s in &m.stripes {
        for p in &s.pieces {
            let Some(node) = &p.node else { continue };
            c.execute(
                "INSERT INTO pieces (h, node, refs) VALUES (?1, ?2, ?3) ON CONFLICT (h, node) DO UPDATE SET refs = refs + ?3",
                params![p.h, node.0, by],
            )?;
        }
    }
    Ok(())
}

/// The pieces of `m` no file names any more (to remove from their nodes).
fn orphans(c: &Connection, m: &Manifest) -> rusqlite::Result<Manifest> {
    let mut out = m.clone();
    for s in out.stripes.iter_mut() {
        for p in s.pieces.iter_mut() {
            if let Some(node) = &p.node {
                let left: Option<i64> = c.query_row("SELECT refs FROM pieces WHERE h = ?1 AND node = ?2", params![p.h, node.0], |r| r.get(0)).optional()?;
                if left.is_some_and(|n| n > 0) {
                    p.node = None;
                }
            }
        }
    }
    Ok(out)
}

pub struct Group {
    cat: Arc<Catalog>,
    root: String,
    ctx: Arc<Ctx>,
}

impl Group {
    pub fn new(cat: Arc<Catalog>, root: &str, ctx: Arc<Ctx>) -> Group {
        Group { cat, root: root.into(), ctx }
    }
}

fn key(p: &RelPath) -> String {
    p.to_string()
}

fn parent_key(p: &RelPath) -> String {
    p.parent().map_or_else(String::new, |x| x.to_string())
}

type Row = (bool, u64, i64, u32, Option<String>);

impl Group {
    fn row(&self, p: &RelPath) -> Result<Option<Row>, FsError> {
        if p.is_root() {
            return Ok(Some((true, 0, 0, 0, None)));
        }
        let (root, k) = (self.root.clone(), key(p));
        self.cat.with(|c| {
            c.query_row("SELECT is_dir, size, mtime, nanos, manifest FROM entries WHERE root = ?1 AND path = ?2", params![root, k], |r| {
                Ok((r.get::<_, i64>(0)? != 0, r.get::<_, i64>(1)? as u64, r.get(2)?, r.get::<_, i64>(3)? as u32, r.get(4)?))
            })
            .optional()
        })
    }

    fn need_dir(&self, p: &RelPath) -> Result<(), FsError> {
        match self.row(p)? {
            Some((true, ..)) => Ok(()),
            Some(_) => Err(FsError::NotDir),
            None => Err(FsError::NotFound),
        }
    }

    /// Removes pieces nobody names any more from their nodes (in the background).
    fn drop_pieces(&self, gone: Vec<Manifest>) {
        if gone.is_empty() {
            return;
        }
        let ctx = self.ctx.clone();
        tokio::spawn(async move {
            for m in gone {
                ctx.delete(&m).await;
            }
        });
    }
}

#[async_trait]
impl Backend for Group {
    async fn stat(&self, p: &RelPath) -> Result<Entry, FsError> {
        let (is_dir, size, mtime, nanos, _) = self.row(p)?.ok_or(FsError::NotFound)?;
        Ok(Entry { name: p.name().unwrap_or("").to_string(), is_dir, size, mtime, nanos })
    }

    async fn list(&self, p: &RelPath) -> Result<Vec<Entry>, FsError> {
        self.need_dir(p)?;
        let (root, k) = (self.root.clone(), key(p));
        let parent = if p.is_root() { "/".to_string() } else { k };
        self.cat.with(|c| {
            let mut s = c.prepare("SELECT name, is_dir, size, mtime, nanos FROM entries WHERE root = ?1 AND parent = ?2")?;
            let rows = s.query_map(params![root, parent], |r| {
                Ok(Entry { name: r.get(0)?, is_dir: r.get::<_, i64>(1)? != 0, size: r.get::<_, i64>(2)? as u64, mtime: r.get(3)?, nanos: r.get::<_, i64>(4)? as u32 })
            })?;
            rows.collect()
        })
    }

    async fn open(&self, p: &RelPath) -> Result<(Entry, Box<dyn ReadSeek>), FsError> {
        let e = self.stat(p).await?;
        if e.is_dir {
            return Err(FsError::IsDir);
        }
        let m = self.row(p)?.and_then(|r| r.4).ok_or_else(|| FsError::Io("the file has no content in the group".into()))?;
        let m: Manifest = serde_json::from_str(&m).map_err(io)?;
        Ok((e, Box::new(Reader::new(self.ctx.clone(), m))))
    }

    async fn write(&self, p: &RelPath, data: ByteStream) -> Result<Entry, FsError> {
        if p.is_root() {
            return Err(FsError::IsDir);
        }
        self.need_dir(&p.parent().unwrap_or_default())?;
        if let Some((true, ..)) = self.row(p)? {
            return Err(FsError::IsDir);
        }
        let salt = {
            use sha2::Digest;
            let d = sha2::Sha256::digest(format!("{}{}", self.root, key(p)).as_bytes());
            u32::from_be_bytes([d[0], d[1], d[2], d[3]]) as usize
        };
        let reader = tokio_util::io::StreamReader::new(data);
        let m = self.ctx.put(reader, salt, None).await.map_err(FsError::Remote)?;
        let (mtime, nanos) = now();
        let js = serde_json::to_string(&m).map_err(io)?;
        let (root, k, parent, name) = (self.root.clone(), key(p), if p.parent().is_none_or(|x| x.is_root()) { "/".to_string() } else { parent_key(p) }, p.name().unwrap_or("").to_string());
        let size = m.size;
        let gone = self.cat.with(|c| {
            let t = c.unchecked_transaction()?;
            let old: Option<String> = t.query_row("SELECT manifest FROM entries WHERE root = ?1 AND path = ?2", params![root, k], |r| r.get(0)).optional()?.flatten();
            t.execute(
                "INSERT INTO entries (root, path, parent, name, is_dir, size, mtime, nanos, manifest) VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, ?7, ?8)
                 ON CONFLICT (root, path) DO UPDATE SET size = ?5, mtime = ?6, nanos = ?7, manifest = ?8",
                params![root, k, parent, name, size as i64, mtime, nanos as i64, js],
            )?;
            refs(&t, &m, 1)?;
            let mut gone = Vec::new();
            if let Some(old) = old.and_then(|o| serde_json::from_str::<Manifest>(&o).ok()) {
                refs(&t, &old, -1)?;
                gone.push(orphans(&t, &old)?);
            }
            t.execute("DELETE FROM pieces WHERE refs <= 0", [])?;
            t.commit()?;
            Ok(gone)
        })?;
        self.drop_pieces(gone);
        Ok(Entry { name: p.name().unwrap_or("").to_string(), is_dir: false, size, mtime, nanos })
    }

    async fn mkdir(&self, p: &RelPath) -> Result<(), FsError> {
        if self.row(p)?.is_some() {
            return Err(FsError::Exists);
        }
        self.need_dir(&p.parent().unwrap_or_default())?;
        let (mtime, nanos) = now();
        let (root, k, parent, name) = (self.root.clone(), key(p), if p.parent().is_none_or(|x| x.is_root()) { "/".to_string() } else { parent_key(p) }, p.name().unwrap_or("").to_string());
        self.cat.with(|c| {
            c.execute(
                "INSERT INTO entries (root, path, parent, name, is_dir, size, mtime, nanos) VALUES (?1, ?2, ?3, ?4, 1, 0, ?5, ?6)",
                params![root, k, parent, name, mtime, nanos as i64],
            )
            .map(|_| ())
        })
    }

    async fn remove(&self, p: &RelPath) -> Result<(), FsError> {
        let root = self.root.clone();
        let (k, all) = (key(p), p.is_root());
        if !all && self.row(p)?.is_none() {
            return Err(FsError::NotFound);
        }
        let gone = self.cat.with(|c| {
            let t = c.unchecked_transaction()?;
            let like = format!("{}/%", k.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
            let ms: Vec<String> = {
                let mut s = t.prepare(
                    "SELECT manifest FROM entries WHERE root = ?1 AND manifest IS NOT NULL AND (?4 OR path = ?2 OR path LIKE ?3 ESCAPE '\\')",
                )?;
                let rows = s.query_map(params![root, k, like, all], |r| r.get::<_, String>(0))?;
                rows.filter_map(|x| x.ok()).collect()
            };
            t.execute("DELETE FROM entries WHERE root = ?1 AND (?4 OR path = ?2 OR path LIKE ?3 ESCAPE '\\')", params![root, k, like, all])?;
            let ms: Vec<Manifest> = ms.iter().filter_map(|m| serde_json::from_str(m).ok()).collect();
            for m in &ms {
                refs(&t, m, -1)?;
            }
            let mut gone = Vec::new();
            for m in &ms {
                gone.push(orphans(&t, m)?);
            }
            t.execute("DELETE FROM pieces WHERE refs <= 0", [])?;
            t.commit()?;
            Ok(gone)
        })?;
        self.drop_pieces(gone);
        Ok(())
    }

    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<(), FsError> {
        if from.is_root() || to.is_root() || to.starts_with(from) {
            return Err(FsError::Invalid("cannot move a folder into itself".into()));
        }
        if self.row(from)?.is_none() {
            return Err(FsError::NotFound);
        }
        if self.row(to)?.is_some() {
            return Err(FsError::Exists);
        }
        self.need_dir(&to.parent().unwrap_or_default())?;
        let (root, f, t_) = (self.root.clone(), key(from), key(to));
        let parent = if to.parent().is_none_or(|x| x.is_root()) { "/".to_string() } else { parent_key(to) };
        let name = to.name().unwrap_or("").to_string();
        self.cat.with(|c| {
            let t = c.unchecked_transaction()?;
            let like = format!("{}/%", f.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
            // the children first (their path and parent start with the old path)
            t.execute(
                "UPDATE entries SET path = ?3 || substr(path, length(?2) + 1),
                   parent = CASE WHEN parent = ?2 THEN ?3 ELSE ?3 || substr(parent, length(?2) + 1) END
                 WHERE root = ?1 AND path LIKE ?4 ESCAPE '\\'",
                params![root, f, t_, like],
            )?;
            t.execute("UPDATE entries SET path = ?3, parent = ?4, name = ?5 WHERE root = ?1 AND path = ?2", params![root, f, t_, parent, name])?;
            t.commit()
        })
    }

    async fn space(&self, _p: &RelPath) -> Result<Option<Space>, FsError> {
        if let Some((at, s)) = *self.cat.space.lock().unwrap_or_else(|e| e.into_inner()) {
            if at.elapsed() < Duration::from_secs(60) {
                return Ok(Some(s));
            }
        }
        let mut sizes = Vec::new();
        let mut kept = 0u64;
        for n in &self.ctx.group.nodes {
            let v = if *n == self.ctx.me { self.ctx.local.report_cached() } else { crate::pieces::space_remote(&self.ctx.link, n).await.unwrap_or_default() };
            sizes.push(v["size"].as_u64().unwrap_or(0));
            kept += v["bytes"].as_u64().unwrap_or(0);
        }
        let size = crate::groups::usable(&sizes, self.ctx.group.data, self.ctx.group.parity);
        let w = (self.ctx.group.data + self.ctx.group.parity) as u64;
        let used = kept / w.max(1) * self.ctx.group.data as u64;
        let s = Space { size, used, free: size.saturating_sub(used) };
        *self.cat.space.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), s));
        Ok(Some(s))
    }

    async fn set_mtime(&self, p: &RelPath, mtime: i64) -> Result<(), FsError> {
        let (root, k) = (self.root.clone(), key(p));
        self.cat.with(|c| c.execute("UPDATE entries SET mtime = ?3, nanos = 0 WHERE root = ?1 AND path = ?2", params![root, k, mtime]).map(|_| ()))
    }

    async fn du(&self, p: &RelPath) -> Result<u64, FsError> {
        let (root, k, all) = (self.root.clone(), key(p), p.is_root());
        let like = format!("{}/%", k.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        self.cat.with(|c| {
            c.query_row(
                "SELECT COALESCE(SUM(size), 0) FROM entries WHERE root = ?1 AND is_dir = 0 AND (?4 OR path = ?2 OR path LIKE ?3 ESCAPE '\\')",
                params![root, k, like, all],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n as u64)
        })
    }
}

/// A location while it is being moved to other storage (the last pass): read, not written.
pub struct ReadOnly(pub Arc<dyn Backend>);

fn moving() -> FsError {
    FsError::Io("these files are being moved to other storage; try again in a minute".into())
}

#[async_trait]
impl Backend for ReadOnly {
    async fn stat(&self, p: &RelPath) -> Result<Entry, FsError> {
        self.0.stat(p).await
    }
    async fn list(&self, p: &RelPath) -> Result<Vec<Entry>, FsError> {
        self.0.list(p).await
    }
    async fn open(&self, p: &RelPath) -> Result<(Entry, Box<dyn ReadSeek>), FsError> {
        self.0.open(p).await
    }
    async fn write(&self, _p: &RelPath, _data: ByteStream) -> Result<Entry, FsError> {
        Err(moving())
    }
    async fn mkdir(&self, _p: &RelPath) -> Result<(), FsError> {
        Err(moving())
    }
    async fn remove(&self, _p: &RelPath) -> Result<(), FsError> {
        Err(moving())
    }
    async fn rename(&self, _from: &RelPath, _to: &RelPath) -> Result<(), FsError> {
        Err(moving())
    }
    async fn space(&self, p: &RelPath) -> Result<Option<Space>, FsError> {
        self.0.space(p).await
    }
    async fn du(&self, p: &RelPath) -> Result<u64, FsError> {
        self.0.du(p).await
    }
}

/// A location whose storage cannot be reached now (its group is gone from node control, or this
/// node cannot reach it): every call says so, nothing falls back to an empty folder.
pub struct Unavailable(pub String);

#[async_trait]
impl Backend for Unavailable {
    async fn stat(&self, _p: &RelPath) -> Result<Entry, FsError> {
        Err(FsError::Remote(self.0.clone()))
    }
    async fn list(&self, _p: &RelPath) -> Result<Vec<Entry>, FsError> {
        Err(FsError::Remote(self.0.clone()))
    }
    async fn open(&self, _p: &RelPath) -> Result<(Entry, Box<dyn ReadSeek>), FsError> {
        Err(FsError::Remote(self.0.clone()))
    }
    async fn write(&self, _p: &RelPath, _data: ByteStream) -> Result<Entry, FsError> {
        Err(FsError::Remote(self.0.clone()))
    }
    async fn mkdir(&self, _p: &RelPath) -> Result<(), FsError> {
        Err(FsError::Remote(self.0.clone()))
    }
    async fn remove(&self, _p: &RelPath) -> Result<(), FsError> {
        Err(FsError::Remote(self.0.clone()))
    }
    async fn rename(&self, _from: &RelPath, _to: &RelPath) -> Result<(), FsError> {
        Err(FsError::Remote(self.0.clone()))
    }
    async fn space(&self, _p: &RelPath) -> Result<Option<Space>, FsError> {
        Ok(None)
    }
}
