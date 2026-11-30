//! Storage groups (Round 26, D-R4): nodes bound together to keep files, as a mirror (RAID 1: every
//! node a whole copy) or with parity (striped: three nodes of 2 TB keep 4 TB, any one may die).
//!
//! - **A group** (node control, [`crate::placement::StorageGroup`]): its nodes, `data` pieces a
//!   stripe is cut into and `parity` pieces added (Reed-Solomon over GF(2^8)), any `parity` of them
//!   may be lost. A mirror is 1 + (nodes - 1): every piece is the whole stripe.
//! - **A file** is cut into stripes of `data` × 1 MiB (the last one shorter); each stripe into its
//!   pieces, each on another node of the group, the first one rotating, so the nodes fill alike.
//!   What comes back is a [`Manifest`]: the size, the SHA-256 of the whole, every stripe's pieces
//!   with their hash and node. Pieces live in the nodes' piece stores (crate::pieces).
//! - **Reading** takes the data pieces (this node's first), and when some are missing, as many
//!   parity pieces as it takes, and rebuilds the stripe.
//! - **At rest** (D7): with the group's key (made from the files service's secret.key, so every
//!   node running files has it and a node that only keeps pieces does not) each stripe is sealed
//!   before it is cut: XChaCha20-Poly1305, the nonce made from the key and the stripe's hash, so the
//!   same stripe seals the same (repair rebuilds pieces that match their hash; equal files still
//!   share their pieces). A piece on its own is neither readable nor changeable unnoticed.
//! - **A node down** while writing: its piece goes to a node of the group the stripe does not use
//!   yet, else it is left out (the stripe is degraded) as long as `data` pieces were kept; repair
//!   puts back what is missing ([`repair`]).

use std::{
    io,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};

use reed_solomon_erasure::galois_8::ReedSolomon;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeek, ReadBuf};

use crate::{
    link::Link,
    pieces::{self, Store},
    placement::{NodeId, StorageGroup},
};

/// A piece of a full stripe.
pub const SHARD: usize = 1 << 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Piece {
    pub h: String,
    /// Where it is; none: it could not be kept anywhere when written (repair puts it somewhere).
    pub node: Option<NodeId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stripe {
    /// The stripe's bytes (each piece is ceil(len / data) long).
    pub len: u32,
    pub pieces: Vec<Piece>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub group: String,
    pub size: u64,
    pub sha256: String,
    pub data: u8,
    pub parity: u8,
    pub stripes: Vec<Stripe>,
    /// 1: each stripe sealed with the group's key before it was cut (24 bytes of nonce and 16 of
    /// tag more than its `len`); 0: as it is (before Round 26's end).
    #[serde(default)]
    pub enc: u8,
}

/// What sealing adds to a stripe: the nonce and the tag.
pub const SEALED: u32 = 24 + 16;

impl Manifest {
    /// The bytes a stripe's pieces were cut from.
    pub fn stored_len(&self, s: &Stripe) -> u32 {
        if self.enc == 1 { s.len + SEALED } else { s.len }
    }

    /// The nodes it keeps pieces on, with how many bytes each.
    pub fn by_node(&self) -> std::collections::BTreeMap<NodeId, u64> {
        let mut m = std::collections::BTreeMap::new();
        for s in &self.stripes {
            let each = (self.stored_len(s) as u64).div_ceil(self.data as u64);
            for p in &s.pieces {
                if let Some(n) = &p.node {
                    *m.entry(n.clone()).or_insert(0) += each;
                }
            }
        }
        m
    }
}

/// What a group can do now: its nodes, this node's piece store, the link to the others.
#[derive(Clone)]
pub struct Ctx {
    pub link: Arc<Link>,
    pub me: NodeId,
    pub local: Store,
    pub name: String,
    pub group: StorageGroup,
    /// The group's key (pieces sealed at rest); None: written as they are.
    pub key: Option<[u8; 32]>,
}

/// How a manifest's pieces stand.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Health {
    pub stripes: usize,
    /// stripes with a piece missing (still readable)
    pub degraded: usize,
    /// stripes with fewer than `data` pieces: lost
    pub lost: usize,
    pub missing_pieces: usize,
}

impl Ctx {
    fn codec(&self) -> Result<ReedSolomon, String> {
        ReedSolomon::new(self.group.data as usize, self.group.parity as usize).map_err(|e| format!("{e:?}"))
    }

    pub async fn put_piece(&self, node: &NodeId, h: &str, b: &[u8]) -> Result<(), String> {
        if *node == self.me {
            let (s, h, b) = (self.local.clone(), h.to_string(), b.to_vec());
            tokio::task::spawn_blocking(move || s.put(&h, &b)).await.map_err(|e| e.to_string())?
        } else {
            pieces::put_remote(&self.link, node, h, b).await
        }
    }

    pub async fn get_piece(&self, node: &NodeId, h: &str) -> Option<Vec<u8>> {
        if *node == self.me {
            let (s, h) = (self.local.clone(), h.to_string());
            tokio::task::spawn_blocking(move || s.get(&h)).await.ok()?.ok()?
        } else {
            pieces::get_remote(&self.link, node, h).await.ok()?
        }
    }

    async fn has_pieces(&self, node: &NodeId, hs: &[String]) -> Option<Vec<bool>> {
        if *node == self.me {
            Some(hs.iter().map(|h| self.local.has(h)).collect())
        } else {
            pieces::has_remote(&self.link, node, hs).await.ok()
        }
    }

    /// The nodes of the group that are up from here (this node, those with a link).
    fn up(&self) -> Vec<NodeId> {
        let peers = self.link.peers();
        self.group.nodes.iter().filter(|n| **n == self.me || peers.contains(n)).cloned().collect()
    }

    fn seal(&self, stripe: &[u8]) -> Result<Vec<u8>, String> {
        seal(&self.key.ok_or("no key for the group")?, stripe)
    }

    fn unseal(&self, sealed: &[u8]) -> Result<Vec<u8>, String> {
        unseal(&self.key.ok_or("these files are sealed and this node has not the group's key")?, sealed)
    }

    /// What a stripe is kept as: sealed when the group has a key.
    fn stored(&self, stripe: &[u8], enc: u8) -> Result<Vec<u8>, String> {
        if enc == 1 { self.seal(stripe) } else { Ok(stripe.to_vec()) }
    }

    /// Cuts one stripe into its pieces (data, then parity).
    fn encode(&self, stripe: &[u8]) -> Result<Vec<Vec<u8>>, String> {
        let k = self.group.data as usize;
        let each = stripe.len().div_ceil(k).max(1);
        let mut shards: Vec<Vec<u8>> = (0..k).map(|i| {
            let mut v = stripe.get(i * each..((i + 1) * each).min(stripe.len())).unwrap_or_default().to_vec();
            v.resize(each, 0);
            v
        }).collect();
        shards.extend((0..self.group.parity).map(|_| vec![0u8; each]));
        self.codec()?.encode(&mut shards).map_err(|e| format!("{e:?}"))?;
        Ok(shards)
    }

    /// Writes one stripe (number `i` of a file whose rotation starts at `salt`).
    async fn put_stripe(&self, i: usize, salt: usize, stripe: &[u8], enc: u8) -> Result<Stripe, String> {
        let shards = self.encode(&self.stored(stripe, enc)?)?;
        let nodes = &self.group.nodes;
        let n = nodes.len();
        let up = self.up();
        let start = (salt + i) % n.max(1);
        // each piece to its node in the rotation; a node down: one up that the stripe does not use yet
        let mut want: Vec<Option<NodeId>> = (0..shards.len()).map(|j| Some(nodes[(start + j) % n].clone())).collect();
        let mut spare: Vec<NodeId> = (shards.len()..n).map(|j| nodes[(start + j) % n].clone()).filter(|x| up.contains(x)).collect();
        for w in want.iter_mut() {
            if w.as_ref().is_some_and(|x| !up.contains(x)) {
                *w = if spare.is_empty() { None } else { Some(spare.remove(0)) };
            }
        }
        let hashes: Vec<String> = shards.iter().map(|s| pieces::sha(s)).collect();
        let writes = want.iter().zip(shards.iter()).zip(hashes.iter()).map(|((w, s), h)| async move {
            match w {
                Some(node) => match self.put_piece(node, h, s).await {
                    Ok(()) => Some(node.clone()),
                    Err(e) => {
                        eprintln!("groups: a piece to {node}: {e}");
                        None
                    }
                },
                None => None,
            }
        });
        let placed: Vec<Option<NodeId>> = futures_util::future::join_all(writes).await;
        let kept = placed.iter().filter(|x| x.is_some()).count();
        if kept < self.group.data as usize {
            return Err(format!("only {kept} of {} pieces of a stripe could be kept (the group's nodes are down)", shards.len()));
        }
        Ok(Stripe { len: stripe.len() as u32, pieces: hashes.into_iter().zip(placed).map(|(h, node)| Piece { h, node }).collect() })
    }

    /// Keeps what `r` reads in the group; `salt` turns the rotation (a file's own); `tr`, when given,
    /// counts what was written.
    pub async fn put(&self, mut r: impl AsyncRead + Unpin, salt: usize, tr: Option<&crate::transfers::Handle>) -> Result<Manifest, String> {
        if self.group.nodes.is_empty() || self.group.data == 0 {
            return Err("the group has no nodes".into());
        }
        let full = SHARD * self.group.data as usize;
        let enc = if self.key.is_some() { 1 } else { 0 };
        let mut whole = Sha256::new();
        let mut stripes = Vec::new();
        let mut size = 0u64;
        // several stripes on their way at once (Round 29: one at a time, a mirror member 48 ms away
        // held writes to about 9 MB/s): up to 32 MiB of stripes, 2 to 16 of them
        let in_flight = (32 * SHARD / full).clamp(2, 16);
        let mut pending = futures_util::stream::FuturesOrdered::new();
        let (mut next, mut read_all) = (0usize, false);
        loop {
            while !read_all && pending.len() < in_flight {
                let mut buf = vec![0u8; full];
                let mut got = 0;
                while got < full {
                    let n = r.read(&mut buf[got..]).await.map_err(|e| e.to_string())?;
                    if n == 0 {
                        break;
                    }
                    got += n;
                }
                if got == 0 && next > 0 {
                    read_all = true;
                    break;
                }
                buf.truncate(got);
                whole.update(&buf);
                size += got as u64;
                let i = next;
                next += 1;
                read_all = got < full;
                pending.push_back(async move { (self.put_stripe(i, salt, &buf, enc).await, got) });
            }
            match futures_util::StreamExt::next(&mut pending).await {
                Some((stripe, got)) => {
                    stripes.push(stripe?);
                    if let Some(t) = tr {
                        t.moved(got as u64);
                    }
                }
                None => break,
            }
        }
        Ok(Manifest { group: self.name.clone(), size, sha256: hex::encode(whole.finalize()), data: self.group.data, parity: self.group.parity, stripes, enc })
    }

    /// One stripe's bytes: the data pieces (this node's first), parity as needed, rebuilt.
    pub async fn read_stripe(&self, m: &Manifest, i: usize) -> Result<Vec<u8>, String> {
        let s = m.stripes.get(i).ok_or("no such stripe")?;
        let k = m.data as usize;
        let mut got: Vec<Option<Vec<u8>>> = vec![None; s.pieces.len()];
        // the order to try: data pieces here, data elsewhere, then parity
        let mut order: Vec<usize> = (0..s.pieces.len()).collect();
        order.sort_by_key(|&j| (j >= k, s.pieces[j].node.as_ref() != Some(&self.me)));
        let mut have = 0;
        // the first k at once; then one by one as needed
        let first: Vec<usize> = order.iter().copied().take(k).collect();
        let fetched = futures_util::future::join_all(first.iter().map(|&j| async move {
            match &s.pieces[j].node {
                Some(n) => self.get_piece(n, &s.pieces[j].h).await,
                None => None,
            }
        }))
        .await;
        for (&j, b) in first.iter().zip(fetched) {
            if b.is_some() {
                have += 1;
            }
            got[j] = b;
        }
        for &j in order.iter().skip(k) {
            if have >= k {
                break;
            }
            if let Some(n) = &s.pieces[j].node {
                if let Some(b) = self.get_piece(n, &s.pieces[j].h).await {
                    got[j] = Some(b);
                    have += 1;
                }
            }
        }
        if have < k {
            return Err(format!("stripe {i}: only {have} of the {k} pieces it needs could be read"));
        }
        if got[..k].iter().any(|x| x.is_none()) {
            let codec = ReedSolomon::new(k, m.parity as usize).map_err(|e| format!("{e:?}"))?;
            codec.reconstruct_data(&mut got).map_err(|e| format!("stripe {i}: {e:?}"))?;
        }
        let mut out = Vec::with_capacity(m.stored_len(s) as usize);
        for b in got.into_iter().take(k).flatten() {
            out.extend_from_slice(&b);
        }
        out.truncate(m.stored_len(s) as usize);
        if m.enc == 1 {
            return self.unseal(&out).map_err(|e| format!("stripe {i}: {e}"));
        }
        Ok(out)
    }

    /// The whole file (tests; files are read with [`Reader`]).
    pub async fn read_all(&self, m: &Manifest) -> Result<Vec<u8>, String> {
        let mut out = Vec::with_capacity(m.size as usize);
        for i in 0..m.stripes.len() {
            out.extend(self.read_stripe(m, i).await?);
        }
        if pieces::sha(&out) != m.sha256 {
            return Err("the file read back is not the one kept".into());
        }
        Ok(out)
    }

    /// How its pieces stand (asks every node that should hold some).
    pub async fn check(&self, m: &Manifest) -> Health {
        let mut by: std::collections::BTreeMap<NodeId, Vec<(usize, usize, String)>> = Default::default();
        let mut h = Health { stripes: m.stripes.len(), ..Default::default() };
        let mut present: Vec<Vec<bool>> = m.stripes.iter().map(|s| vec![false; s.pieces.len()]).collect();
        for (i, s) in m.stripes.iter().enumerate() {
            for (j, p) in s.pieces.iter().enumerate() {
                if let Some(n) = &p.node {
                    by.entry(n.clone()).or_default().push((i, j, p.h.clone()));
                }
            }
        }
        for (node, l) in by {
            let hs: Vec<String> = l.iter().map(|x| x.2.clone()).collect();
            if let Some(has) = self.has_pieces(&node, &hs).await {
                for ((i, j, _), ok) in l.iter().zip(has) {
                    present[*i][*j] = ok;
                }
            }
        }
        for p in present {
            let n = p.iter().filter(|x| **x).count();
            h.missing_pieces += p.len() - n;
            if n < m.data as usize {
                h.lost += 1;
            } else if n < p.len() {
                h.degraded += 1;
            }
        }
        h
    }

    /// Puts back what is missing: each degraded stripe rebuilt from the pieces left, its missing
    /// pieces written to their node when it is up (and still in the group), else to one of the
    /// group that the stripe does not use. The manifest with the pieces where they are now, and
    /// how many were written.
    pub async fn repair(&self, m: &Manifest, tr: Option<&crate::transfers::Handle>) -> Result<(Manifest, usize), String> {
        let mut out = m.clone();
        let mut written = 0;
        let up = self.up();
        for i in 0..m.stripes.len() {
            let s = &m.stripes[i];
            let hs: Vec<String> = s.pieces.iter().map(|p| p.h.clone()).collect();
            // which are there
            let mut there = vec![false; s.pieces.len()];
            for (j, p) in s.pieces.iter().enumerate() {
                if let Some(n) = p.node.as_ref().filter(|n| up.contains(n) && self.group.nodes.contains(n)) {
                    there[j] = self.has_pieces(n, &hs[j..=j]).await.is_some_and(|v| v == [true]);
                }
            }
            if there.iter().all(|x| *x) {
                if let Some(t) = tr {
                    t.skipped(s.len as u64);
                }
                continue;
            }
            let data = self.read_stripe(m, i).await?;
            let shards = self.encode(&self.stored(&data, m.enc)?)?;
            let used: Vec<NodeId> = s.pieces.iter().zip(&there).filter(|(_, ok)| **ok).filter_map(|(p, _)| p.node.clone()).collect();
            let mut spare: Vec<NodeId> = up.iter().filter(|n| !used.contains(n)).cloned().collect();
            for (j, ok) in there.iter().enumerate() {
                if *ok {
                    continue;
                }
                if pieces::sha(&shards[j]) != s.pieces[j].h {
                    return Err(format!("stripe {i}: a rebuilt piece is not the one kept (a group changed its data / parity?)"));
                }
                let own = s.pieces[j].node.clone().filter(|n| up.contains(n) && self.group.nodes.contains(n) && !used.contains(n));
                let target = match own {
                    Some(n) => {
                        spare.retain(|x| *x != n);
                        Some(n)
                    }
                    None => (!spare.is_empty()).then(|| spare.remove(0)),
                };
                let Some(target) = target else { continue };
                self.put_piece(&target, &s.pieces[j].h, &shards[j]).await?;
                out.stripes[i].pieces[j].node = Some(target);
                written += 1;
            }
            if let Some(t) = tr {
                t.moved(s.len as u64);
            }
        }
        Ok((out, written))
    }

    /// Removes the pieces of a file no longer kept (a piece other files share stays: callers pass
    /// only the pieces no manifest of theirs still names).
    pub async fn delete(&self, m: &Manifest) {
        let mut by: std::collections::BTreeMap<NodeId, Vec<String>> = Default::default();
        for s in &m.stripes {
            for p in &s.pieces {
                if let Some(n) = &p.node {
                    by.entry(n.clone()).or_default().push(p.h.clone());
                }
            }
        }
        for (n, hs) in by {
            if n == self.me {
                for h in &hs {
                    self.local.remove(h);
                }
            } else {
                let _ = pieces::del_remote(&self.link, &n, &hs).await;
            }
        }
    }
}

/// A stripe sealed with a group's key; the nonce from the key and the stripe, so the same stripe
/// seals the same.
pub fn seal(key: &[u8; 32], stripe: &[u8]) -> Result<Vec<u8>, String> {
    use chacha20poly1305::{XChaCha20Poly1305, XNonce, aead::{Aead, KeyInit}};
    let mut h = Sha256::new();
    h.update(b"osada piece nonce v1\0");
    h.update(key);
    h.update(Sha256::digest(stripe));
    let nonce: [u8; 32] = h.finalize().into();
    let c = XChaCha20Poly1305::new_from_slice(key).map_err(|e| e.to_string())?;
    let ct = c.encrypt(XNonce::from_slice(&nonce[..24]), stripe).map_err(|_| "sealing a stripe failed".to_string())?;
    let mut out = nonce[..24].to_vec();
    out.extend(ct);
    Ok(out)
}

pub fn unseal(key: &[u8; 32], sealed: &[u8]) -> Result<Vec<u8>, String> {
    use chacha20poly1305::{XChaCha20Poly1305, XNonce, aead::{Aead, KeyInit}};
    if sealed.len() < SEALED as usize {
        return Err("a sealed stripe too short".into());
    }
    let c = XChaCha20Poly1305::new_from_slice(key).map_err(|e| e.to_string())?;
    c.decrypt(XNonce::from_slice(&sealed[..24]), &sealed[24..]).map_err(|_| "a stripe does not open with the group's key (changed, or another key)".to_string())
}

/// A file of a group rebuilt from folders of pieces alone, without any node running (`osada
/// pieces-open`, disaster recovery): each piece looked up by its hash in `dirs` (a piece store's
/// `<dir>/<2 hex>/<hash>`, or the folder itself), stripes rebuilt from parity where pieces are
/// missing, opened with `key` when sealed, the whole checked against its SHA-256.
pub fn open_offline(m: &Manifest, key: Option<&[u8; 32]>, dirs: &[std::path::PathBuf]) -> Result<Vec<u8>, String> {
    let find = |h: &str| -> Option<Vec<u8>> {
        if h.len() < 3 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        dirs.iter().find_map(|d| {
            [d.join(&h[..2]).join(h), d.join("pieces").join(&h[..2]).join(h), d.join(h)].into_iter().find_map(|p| std::fs::read(p).ok().filter(|b| pieces::sha(b) == h))
        })
    };
    let k = m.data as usize;
    let mut out = Vec::with_capacity(m.size as usize);
    for (i, s) in m.stripes.iter().enumerate() {
        let mut got: Vec<Option<Vec<u8>>> = s.pieces.iter().map(|p| find(&p.h)).collect();
        let have = got.iter().filter(|x| x.is_some()).count();
        if have < k {
            return Err(format!("stripe {i}: {have} of the {k} pieces it needs found"));
        }
        if got[..k].iter().any(|x| x.is_none()) {
            let codec = ReedSolomon::new(k, m.parity as usize).map_err(|e| format!("{e:?}"))?;
            codec.reconstruct_data(&mut got).map_err(|e| format!("stripe {i}: {e:?}"))?;
        }
        let mut b: Vec<u8> = got.into_iter().take(k).flatten().flatten().collect();
        b.truncate(m.stored_len(s) as usize);
        if m.enc == 1 {
            b = unseal(key.ok_or("the pieces are sealed: the files service's secret.key is needed")?, &b).map_err(|e| format!("stripe {i}: {e}"))?;
        }
        out.extend(b);
    }
    if pieces::sha(&out) != m.sha256 {
        return Err("the file rebuilt is not the one kept (SHA-256 differs)".into());
    }
    Ok(out)
}

/// The usable bytes of a group whose nodes have these sizes: each stripe's pieces on as many
/// different nodes, the rotation filling them alike.
pub fn usable(sizes: &[u64], data: u8, parity: u8) -> u64 {
    let n = sizes.len() as u64;
    let w = (data + parity) as u64;
    if n == 0 || w == 0 || w > n {
        return 0;
    }
    let smallest = sizes.iter().copied().min().unwrap_or(0);
    let raw = (sizes.iter().sum::<u64>()).min(smallest.saturating_mul(n));
    raw / w * data as u64
}

/// A file kept in a group, read as a file: a stripe at a time, as the reader gets there, the next
/// few already on their way (Round 29: read-ahead, up to 16 MiB).
pub struct Reader {
    ctx: Arc<Ctx>,
    m: Arc<Manifest>,
    pos: u64,
    cur: Option<(usize, Arc<Vec<u8>>)>,
    ahead: std::collections::VecDeque<(usize, tokio::task::JoinHandle<Result<Vec<u8>, String>>)>,
}

impl Reader {
    pub fn new(ctx: Arc<Ctx>, m: Manifest) -> Reader {
        Reader { ctx, m: Arc::new(m), pos: 0, cur: None, ahead: Default::default() }
    }

    fn full(&self) -> u64 {
        SHARD as u64 * self.m.data as u64
    }

    fn depth(&self) -> usize {
        (16 * SHARD / self.full().max(1) as usize).clamp(1, 4)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        for (_, h) in self.ahead.drain(..) {
            h.abort();
        }
    }
}

impl AsyncRead for Reader {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        loop {
            if self.pos >= self.m.size || buf.remaining() == 0 {
                return Poll::Ready(Ok(()));
            }
            let si = (self.pos / self.full()) as usize;
            if let Some((i, b)) = &self.cur {
                if *i == si {
                    let off = (self.pos - si as u64 * self.full()) as usize;
                    let n = buf.remaining().min(b.len().saturating_sub(off));
                    if n == 0 {
                        return Poll::Ready(Err(io::Error::other("a stripe shorter than it says")));
                    }
                    buf.put_slice(&b[off..off + n]);
                    self.pos += n as u64;
                    return Poll::Ready(Ok(()));
                }
            }
            // what is on its way and not wanted any more (a seek): dropped
            let depth = self.depth();
            while self.ahead.front().is_some_and(|(i, _)| *i != si) {
                if let Some((_, h)) = self.ahead.pop_front() {
                    h.abort();
                }
            }
            let last = self.m.stripes.len();
            let mut want = self.ahead.back().map_or(si, |(i, _)| i + 1);
            while self.ahead.len() < depth && want < last {
                let (ctx, m) = (self.ctx.clone(), self.m.clone());
                let i = want;
                self.ahead.push_back((i, tokio::spawn(async move { ctx.read_stripe(&m, i).await })));
                want += 1;
            }
            let Some((_, h)) = self.ahead.front_mut() else {
                return Poll::Ready(Err(io::Error::other("no such stripe")));
            };
            match Pin::new(h).poll(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(r) => {
                    self.ahead.pop_front();
                    match r.map_err(|e| e.to_string()).and_then(|x| x) {
                        Ok(b) => self.cur = Some((si, Arc::new(b))),
                        Err(e) => return Poll::Ready(Err(io::Error::other(e))),
                    }
                }
            }
        }
    }
}

impl AsyncSeek for Reader {
    fn start_seek(mut self: Pin<&mut Self>, position: io::SeekFrom) -> io::Result<()> {
        let size = self.m.size as i64;
        let to = match position {
            io::SeekFrom::Start(p) => p as i64,
            io::SeekFrom::End(d) => size + d,
            io::SeekFrom::Current(d) => self.pos as i64 + d,
        };
        if to < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "before the start"));
        }
        self.pos = to as u64;
        Ok(())
    }

    fn poll_complete(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<u64>> {
        Poll::Ready(Ok(self.pos))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pki::Ca;

    fn n(s: &str) -> NodeId {
        NodeId(s.into())
    }

    /// Three nodes, 2 + 1: a file of 5.5 MiB kept, read back whole and from an offset; one node's
    /// pieces gone: still read, then repaired onto the two left as the group is changed to them…
    /// and with all three back, repaired onto its own node again.
    #[tokio::test]
    async fn three_nodes_any_one_may_die() {
        let ca = Ca::new().unwrap();
        let tmp = std::env::temp_dir().join(format!("groups-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let names = ["a", "b", "c"];
        let mut links = Vec::new();
        for name in names {
            let l = Link::bind(&ca.issue(name).unwrap().tls().unwrap(), "127.0.0.1:0".parse().unwrap()).unwrap();
            l.spawn_accept();
            let dir = tmp.join(name);
            l.take_streams(crate::relay::dispatch(vec![(pieces::KIND, pieces::server(Arc::new(move || dir.clone())))]));
            links.push(l);
        }
        links[0].dial(&n("b"), links[1].local_addr().unwrap()).await.unwrap();
        links[0].dial(&n("c"), links[2].local_addr().unwrap()).await.unwrap();
        let group = StorageGroup { data: 2, parity: 1, nodes: names.iter().map(|x| n(x)).collect() };
        let ctx = Ctx { link: links[0].clone(), me: n("a"), local: Store::new(&tmp.join("a")), name: "g".into(), group, key: None };
        let file: Vec<u8> = (0..(5 * SHARD + SHARD / 2)).map(|i| (i * 7 % 253) as u8).collect();
        let m = ctx.put(&file[..], 1, None).await.unwrap();
        assert_eq!((m.size as usize, m.stripes.len()), (file.len(), 3));
        assert_eq!(ctx.read_all(&m).await.unwrap(), file);
        let by = m.by_node();
        assert_eq!(by.len(), 3, "every node holds pieces: {by:?}");
        // the reader, from an offset across a stripe's end
        let mut r = Reader::new(Arc::new(ctx.clone()), m.clone());
        tokio::io::AsyncSeekExt::seek(&mut r, io::SeekFrom::Start((2 * SHARD - 10) as u64)).await.unwrap();
        let mut got = vec![0u8; 30];
        r.read_exact(&mut got).await.unwrap();
        assert_eq!(&got[..], &file[2 * SHARD - 10..2 * SHARD + 20]);
        // c's pieces gone (its disk died): read all the same
        std::fs::remove_dir_all(tmp.join("c").join("pieces")).unwrap();
        assert_eq!(ctx.read_all(&m).await.unwrap(), file);
        let h = ctx.check(&m).await;
        assert_eq!((h.lost, h.degraded > 0), (0, true), "{h:?}");
        // repaired: c is up (its disk replaced), its pieces come back
        let (m2, written) = ctx.repair(&m, None).await.unwrap();
        assert!(written > 0);
        assert_eq!(ctx.check(&m2).await, Health { stripes: 3, ..Default::default() });
        assert_eq!(ctx.read_all(&m2).await.unwrap(), file);
        // two pieces of a stripe gone: lost (2 + 1 bears one)
        std::fs::remove_dir_all(tmp.join("b").join("pieces")).unwrap();
        std::fs::remove_dir_all(tmp.join("c").join("pieces")).unwrap();
        assert!(ctx.check(&m2).await.lost > 0);
        // a mirror of three: one node is enough
        let mirror = Ctx { group: StorageGroup { data: 1, parity: 2, nodes: names.iter().map(|x| n(x)).collect() }, ..ctx.clone() };
        let m3 = mirror.put(&file[..SHARD + 5], 0, None).await.unwrap();
        std::fs::remove_dir_all(tmp.join("a").join("pieces")).unwrap();
        std::fs::remove_dir_all(tmp.join("b").join("pieces")).unwrap();
        assert_eq!(mirror.read_all(&m3).await.unwrap(), &file[..SHARD + 5]);
        // sealed at rest: no piece holds the file's bytes; read, rebuilt and repaired all the same
        let sealed = Ctx { key: Some([7u8; 32]), group: StorageGroup { data: 2, parity: 1, nodes: names.iter().map(|x| n(x)).collect() }, ..ctx.clone() };
        let text: Vec<u8> = b"a secret line that no node keeping pieces may read\n".repeat(60_000);
        let m4 = sealed.put(&text[..], 2, None).await.unwrap();
        assert_eq!(m4.enc, 1);
        let needle = &text[..40];
        for name in names {
            for d in std::fs::read_dir(tmp.join(name).join("pieces")).into_iter().flatten().flatten() {
                for f in std::fs::read_dir(d.path()).into_iter().flatten().flatten() {
                    let b = std::fs::read(f.path()).unwrap();
                    assert!(!b.windows(needle.len()).any(|w| w == needle), "a piece on {name} holds the plain text");
                }
            }
        }
        assert_eq!(sealed.read_all(&m4).await.unwrap(), text);
        let again = sealed.put(&text[..], 2, None).await.unwrap();
        assert_eq!(again.stripes, m4.stripes, "the same file seals to the same pieces");
        std::fs::remove_dir_all(tmp.join("b").join("pieces")).unwrap();
        assert_eq!(sealed.read_all(&m4).await.unwrap(), text, "rebuilt from parity, then opened");
        let (m5, written) = sealed.repair(&m4, None).await.unwrap();
        assert!(written > 0);
        assert_eq!(sealed.check(&m5).await, Health { stripes: m4.stripes.len(), ..Default::default() });
        let wrong = Ctx { key: Some([8u8; 32]), ..sealed.clone() };
        assert!(wrong.read_all(&m4).await.is_err(), "another key does not open them");
        let none = Ctx { key: None, ..sealed.clone() };
        assert!(none.read_all(&m4).await.is_err());
        assert_eq!(usable(&[2_000, 2_000, 2_000], 2, 1), 4_000);
        assert_eq!(usable(&[2_000, 2_000], 1, 1), 2_000);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
