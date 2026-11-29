//! A node's pieces (Round 26, D-R4): what storage groups (crate::groups) keep on it, each piece
//! named by its content's SHA-256, in the node's files folder (`<files>/pieces/<2 hex>/<hash>`; the
//! folder the node card's "keep files here" picks, D-U41). A piece is written whole or not at all
//! (a temporary name, fsync, rename) and checked against its name when read: one that does not
//! match is set aside (`.bad`) and counts as missing, so the group rebuilds it.
//!
//! Other nodes reach it on streams of kind `piece` (head `op`: put, get, has, del, space); a piece is
//! at most [`MAX`] bytes.

use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

use futures_util::FutureExt;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{
    link::{self, Link, StreamHandler},
    placement::NodeId,
};

pub const KIND: &str = "piece";
/// The largest piece (a stripe's shard, crate::groups::SHARD, and room).
pub const MAX: usize = 8 << 20;

pub fn sha(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}

fn valid_meta(n: &str) -> bool {
    (1..=80).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn valid(h: &str) -> bool {
    h.len() == 64 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[derive(Clone, Debug)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    /// The pieces in `files` (the node's files folder).
    pub fn new(files: &Path) -> Store {
        Store { dir: files.join("pieces") }
    }

    fn path(&self, h: &str) -> Result<PathBuf, String> {
        if !valid(h) {
            return Err(format!("not a piece's name: {h:?}"));
        }
        Ok(self.dir.join(&h[..2]).join(h))
    }

    pub fn put(&self, h: &str, b: &[u8]) -> Result<(), String> {
        let p = self.path(h)?;
        if sha(b) != h {
            return Err("the piece is not what its name says".into());
        }
        if std::fs::metadata(&p).is_ok_and(|m| m.len() == b.len() as u64) {
            return Ok(());
        }
        let d = p.parent().expect("a folder");
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        let tmp = d.join(format!(".{h}.{}", std::process::id()));
        let mut f = std::fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        f.write_all(b).and_then(|_| f.sync_all()).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("writing a piece: {e}")
        })?;
        std::fs::rename(&tmp, &p).map_err(|e| format!("{}: {e}", p.display()))
    }

    /// The piece, if it is here and whole.
    pub fn get(&self, h: &str) -> Result<Option<Vec<u8>>, String> {
        let p = self.path(h)?;
        let b = match std::fs::read(&p) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{}: {e}", p.display())),
        };
        if sha(&b) != h {
            // rotten: set aside, missing from now on
            let _ = std::fs::rename(&p, p.with_extension("bad"));
            eprintln!("pieces: {h} did not match its content; set aside");
            return Ok(None);
        }
        Ok(Some(b))
    }

    pub fn has(&self, h: &str) -> bool {
        self.path(h).is_ok_and(|p| p.is_file())
    }

    pub fn remove(&self, h: &str) {
        if let Ok(p) = self.path(h) {
            let _ = std::fs::remove_file(p);
        }
    }

    /// How many pieces, and their bytes.
    pub fn usage(&self) -> (u64, u64) {
        let (mut n, mut bytes) = (0, 0);
        for d in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            for f in std::fs::read_dir(d.path()).into_iter().flatten().flatten() {
                if f.file_name().to_str().is_some_and(valid) {
                    n += 1;
                    bytes += f.metadata().map_or(0, |m| m.len());
                }
            }
        }
        (n, bytes)
    }

    /// Room on the volume: size and free bytes.
    pub fn space(&self) -> Option<(u64, u64)> {
        let mut at = self.dir.clone();
        while !at.exists() {
            at = at.parent()?.to_path_buf();
        }
        crate::nodeinfo::fs_of(&at)
    }

    /// [`Store::report`], counted at most every five minutes in the background (millions of pieces
    /// take a while to walk); the room on the volume is always now.
    pub fn report_cached(&self) -> Value {
        use std::sync::Mutex;
        static LAST: Mutex<Option<(std::time::Instant, PathBuf, (u64, u64), bool)>> = Mutex::new(None);
        let mut l = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let stale = l.as_ref().is_none_or(|(at, d, _, busy)| *d != self.dir || (!busy && at.elapsed() > std::time::Duration::from_secs(300)));
        if stale {
            let (n, b) = l.as_ref().filter(|x| x.1 == self.dir).map_or((0, 0), |x| x.2);
            *l = Some((std::time::Instant::now(), self.dir.clone(), (n, b), true));
            let me = self.clone();
            std::thread::spawn(move || {
                let u = me.usage();
                *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some((std::time::Instant::now(), me.dir.clone(), u, false));
            });
        }
        let (n, bytes) = l.as_ref().map_or((0, 0), |x| x.2);
        drop(l);
        let (size, free) = self.space().unwrap_or((0, 0));
        json!({ "pieces": n, "bytes": bytes, "size": size, "free": free, "dir": self.dir.display().to_string() })
    }

    pub fn report(&self) -> Value {
        let (n, bytes) = self.usage();
        let (size, free) = self.space().unwrap_or((0, 0));
        json!({ "pieces": n, "bytes": bytes, "size": size, "free": free, "dir": self.dir.display().to_string() })
    }
}

/// Answers other nodes' streams of kind `piece`; `files`: this node's files folder (looked up each
/// time: the node card may move it).
pub fn server(files: Arc<dyn Fn() -> PathBuf + Send + Sync>) -> StreamHandler {
    Arc::new(move |_peer: NodeId, _kind: String, head: Value, mut send: quinn::SendStream, mut recv: quinn::RecvStream| {
        let store = Store::new(&files());
        async move {
            let h = head["h"].as_str().unwrap_or_default().to_string();
            let hs: Vec<String> = head["hs"].as_array().map(|l| l.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
            let answer = match head["op"].as_str().unwrap_or_default() {
                "put" => match recv.read_to_end(MAX).await {
                    Ok(b) => {
                        let s = store.clone();
                        let h = h.clone();
                        match tokio::task::spawn_blocking(move || s.put(&h, &b)).await {
                            Ok(Ok(())) => json!({ "ok": true }),
                            Ok(Err(e)) => json!({ "ok": false, "error": e }),
                            Err(e) => json!({ "ok": false, "error": e.to_string() }),
                        }
                    }
                    Err(e) => json!({ "ok": false, "error": e.to_string() }),
                },
                "get" => {
                    let s = store.clone();
                    match tokio::task::spawn_blocking(move || s.get(&h)).await {
                        Ok(Ok(Some(b))) => {
                            if link::write_head(&mut send, json!({ "ok": true, "len": b.len() })).await.is_ok() {
                                let _ = send.write_all(&b).await;
                            }
                            let _ = send.finish();
                            return;
                        }
                        Ok(Ok(None)) => json!({ "ok": true, "missing": true }),
                        Ok(Err(e)) => json!({ "ok": false, "error": e }),
                        Err(e) => json!({ "ok": false, "error": e.to_string() }),
                    }
                }
                "has" => json!({ "ok": true, "has": hs.iter().map(|h| store.has(h)).collect::<Vec<_>>() }),
                "del" => {
                    for h in &hs {
                        store.remove(h);
                    }
                    json!({ "ok": true })
                }
                // a small note (the catalog copy's manifest, Round 26): <pieces>/meta/<name>.json
                "meta-put" => match recv.read_to_end(1 << 20).await {
                    Ok(b) if valid_meta(&h) => {
                        let p = store.dir.join("meta");
                        let r = std::fs::create_dir_all(&p).and_then(|_| {
                            let tmp = p.join(format!(".{h}.tmp"));
                            std::fs::write(&tmp, &b)?;
                            std::fs::rename(&tmp, p.join(format!("{h}.json")))
                        });
                        match r {
                            Ok(()) => json!({ "ok": true }),
                            Err(e) => json!({ "ok": false, "error": e.to_string() }),
                        }
                    }
                    Ok(_) => json!({ "ok": false, "error": "not a note's name" }),
                    Err(e) => json!({ "ok": false, "error": e.to_string() }),
                },
                "meta-get" if valid_meta(&h) => match std::fs::read(store.dir.join("meta").join(format!("{h}.json"))) {
                    Ok(b) => json!({ "ok": true, "note": serde_json::from_slice::<Value>(&b).unwrap_or(Value::Null) }),
                    Err(_) => json!({ "ok": true, "note": null }),
                },
                "space" => {
                    let s = store.clone();
                    let mut v = tokio::task::spawn_blocking(move || s.report()).await.unwrap_or(Value::Null);
                    v["ok"] = json!(true);
                    v
                }
                other => json!({ "ok": false, "error": format!("unknown op {other:?}") }),
            };
            let _ = link::write_head(&mut send, answer).await;
            let _ = send.finish();
        }
        .boxed()
    })
}

async fn ask(link: &Link, node: &NodeId, head: Value, body: Option<&[u8]>) -> Result<(Value, quinn::RecvStream), String> {
    let (mut tx, mut rx) = link.open_stream(node, KIND, head).await.map_err(|e| e.0)?;
    if let Some(b) = body {
        tx.write_all(b).await.map_err(|e| e.to_string())?;
    }
    let _ = tx.finish();
    let a = tokio::time::timeout(std::time::Duration::from_secs(120), link::read_head(&mut rx)).await.map_err(|_| "no answer".to_string())?.map_err(|e| e.0)?;
    if a["ok"] != true {
        return Err(a["error"].as_str().unwrap_or("refused").to_string());
    }
    Ok((a, rx))
}

pub async fn put_remote(link: &Link, node: &NodeId, h: &str, b: &[u8]) -> Result<(), String> {
    ask(link, node, json!({ "op": "put", "h": h }), Some(b)).await.map(|_| ())
}

pub async fn get_remote(link: &Link, node: &NodeId, h: &str) -> Result<Option<Vec<u8>>, String> {
    let (a, mut rx) = ask(link, node, json!({ "op": "get", "h": h }), None).await?;
    if a["missing"] == true {
        return Ok(None);
    }
    let b = rx.read_to_end(MAX).await.map_err(|e| e.to_string())?;
    if sha(&b) != h {
        return Ok(None);
    }
    Ok(Some(b))
}

pub async fn has_remote(link: &Link, node: &NodeId, hs: &[String]) -> Result<Vec<bool>, String> {
    let (a, _) = ask(link, node, json!({ "op": "has", "hs": hs }), None).await?;
    Ok(a["has"].as_array().map(|l| l.iter().map(|x| x == true).collect()).unwrap_or_default())
}

pub async fn del_remote(link: &Link, node: &NodeId, hs: &[String]) -> Result<(), String> {
    ask(link, node, json!({ "op": "del", "hs": hs }), None).await.map(|_| ())
}

/// Keeps a small note (JSON) on `node` under `name`.
pub async fn meta_put(link: &Link, node: &NodeId, name: &str, v: &Value) -> Result<(), String> {
    let b = serde_json::to_vec(v).map_err(|e| e.to_string())?;
    ask(link, node, json!({ "op": "meta-put", "h": name }), Some(&b)).await.map(|_| ())
}

pub async fn meta_get(link: &Link, node: &NodeId, name: &str) -> Result<Value, String> {
    ask(link, node, json!({ "op": "meta-get", "h": name }), None).await.map(|(a, _)| a["note"].clone())
}

impl Store {
    /// The same note, kept here.
    pub fn meta_put_local(&self, name: &str, v: &Value) -> Result<(), String> {
        if !valid_meta(name) {
            return Err("not a note's name".into());
        }
        let p = self.dir.join("meta");
        std::fs::create_dir_all(&p).map_err(|e| e.to_string())?;
        let tmp = p.join(format!(".{name}.tmp"));
        std::fs::write(&tmp, serde_json::to_vec(v).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, p.join(format!("{name}.json"))).map_err(|e| e.to_string())
    }
}

pub async fn space_remote(link: &Link, node: &NodeId) -> Result<Value, String> {
    ask(link, node, json!({ "op": "space" }), None).await.map(|(a, _)| a)
}
