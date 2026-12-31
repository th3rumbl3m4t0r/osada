//! The Loro document everyone in a room shares, with this person's undo steps and what an import
//! or an undo changed, for the app's side to take over.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use loro::cursor::{Cursor, Side};
use loro::event::Diff;
use loro::{ContainerID, ContainerTrait, EventTriggerKind, ExportMode, Frontiers, LoroDoc, LoroError, LoroResult, LoroText, Subscription, TextDelta, UndoManager, VersionVector};

use crate::rich::Styles;

/// What changed that the app's model doesn't have yet.
#[derive(Default)]
pub struct Changes {
    /// Texts, from their beginning on.
    pub texts: HashMap<ContainerID, Vec<Delta>>,
    /// Maps, by the keys that changed.
    pub maps: HashMap<ContainerID, HashSet<String>>,
    /// Every container that changed or has one that did.
    pub touched: HashSet<ContainerID>,
}

/// Characters of a text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Delta {
    Keep(usize),
    /// Kept, with other attributes.
    Restyle(usize),
    Put(usize),
    Take(usize),
}

/// First `a`, then `b`, as one change of the text there was before both.
fn after(a: &[Delta], b: &[Delta]) -> Vec<Delta> {
    let mut out: Vec<Delta> = Vec::new();
    let put = |out: &mut Vec<Delta>, d: Delta| {
        match (out.last_mut(), d) {
            (_, Delta::Keep(0) | Delta::Restyle(0) | Delta::Put(0) | Delta::Take(0)) => {}
            (Some(Delta::Keep(m)), Delta::Keep(n)) | (Some(Delta::Restyle(m)), Delta::Restyle(n)) | (Some(Delta::Put(m)), Delta::Put(n)) | (Some(Delta::Take(m)), Delta::Take(n)) => *m += n,
            _ => out.push(d),
        }
    };
    let mut a = a.iter().copied().peekable();
    // what is left of `a`'s piece `b` is in
    let mut piece: Option<Delta> = None;
    for &d in b {
        let (mut n, kind) = match d {
            Delta::Put(n) => {
                put(&mut out, Delta::Put(n));
                continue;
            }
            Delta::Keep(n) => (n, 0),
            Delta::Restyle(n) => (n, 1),
            Delta::Take(n) => (n, 2),
        };
        while n > 0 {
            let p = match piece.take().or_else(|| a.next()) {
                Some(Delta::Take(k)) => {
                    put(&mut out, Delta::Take(k));
                    continue;
                }
                Some(p) => p,
                None => Delta::Keep(n),
            };
            let (Delta::Keep(k) | Delta::Restyle(k) | Delta::Put(k) | Delta::Take(k)) = p;
            let m = k.min(n);
            put(
                &mut out,
                match (p, kind) {
                    (Delta::Put(_), 2) => Delta::Put(0),
                    (Delta::Put(_), _) => Delta::Put(m),
                    (_, 2) => Delta::Take(m),
                    (Delta::Keep(_), 0) => Delta::Keep(m),
                    _ => Delta::Restyle(m),
                },
            );
            n -= m;
            if k > m {
                piece = Some(match p {
                    Delta::Put(_) => Delta::Put(k - m),
                    Delta::Restyle(_) => Delta::Restyle(k - m),
                    _ => Delta::Keep(k - m),
                });
            }
        }
    }
    piece.into_iter().chain(a).for_each(|d| put(&mut out, d));
    out
}

impl Changes {
    fn then(&mut self, next: Changes) {
        for (c, d) in next.texts {
            match self.texts.entry(c) {
                std::collections::hash_map::Entry::Occupied(mut e) => {
                    let both = after(e.get(), &d);
                    e.insert(both);
                }
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(d);
                }
            }
        }
        for (c, k) in next.maps {
            self.maps.entry(c).or_default().extend(k);
        }
        self.touched.extend(next.touched);
    }
    pub fn is_empty(&self) -> bool {
        self.touched.is_empty()
    }
    pub fn touches(&self, c: &impl ContainerTrait) -> bool {
        self.touched.contains(&c.id())
    }
    /// The keys of the root map `name` of which something changed: the entry itself, or in it.
    pub fn under(&self, doc: &LoroDoc, name: &str) -> HashSet<String> {
        let root = doc.get_map(name);
        if !self.touches(&root) {
            return HashSet::new();
        }
        let mut out = self.maps.get(&root.id()).cloned().unwrap_or_default();
        root.for_each(|k, v| {
            if let loro::ValueOrContainer::Container(c) = v {
                if self.touches(&c) {
                    out.insert(k.to_string());
                }
            }
        });
        out
    }
}

pub struct Shared {
    pub doc: LoroDoc,
    pub styles: Styles,
    /// This client's number in the room: what it makes new has it in its id.
    pub slot: u32,
    undo: UndoManager,
    seen: Arc<Mutex<Vec<Changes>>>,
    _sub: Subscription,
    sent: VersionVector,
    n: std::cell::Cell<u64>,
    /// What comes next is no longer the undo step on top.
    fresh: bool,
}

/// The origin of what isn't the person's own doing (the file's content, what the app derives): undo
/// leaves it alone.
pub const SEED: &str = "seed";

impl Shared {
    pub fn new(slot: u32, peer: u64) -> LoroResult<Shared> {
        let doc = LoroDoc::new();
        doc.set_peer_id(peer)?;
        Ok(Self::of(doc, slot))
    }

    fn of(doc: LoroDoc, slot: u32) -> Shared {
        let seen: Arc<Mutex<Vec<Changes>>> = Arc::default();
        let q = seen.clone();
        let sub = doc.subscribe_root(Arc::new(move |e| {
            if matches!(e.triggered_by, EventTriggerKind::Local) && e.origin != "undo" && e.origin != "redo" {
                return;
            }
            let mut c = Changes::default();
            for d in &e.events {
                c.touched.insert(d.target.clone());
                c.touched.extend(d.path.iter().map(|p| p.0.clone()));
                match &d.diff {
                    Diff::Text(t) => {
                        c.texts.insert(d.target.clone(), t.iter().map(delta).collect());
                    }
                    Diff::Map(m) => {
                        c.maps.entry(d.target.clone()).or_default().extend(m.updated.keys().map(|k| k.to_string()));
                    }
                    _ => {}
                }
            }
            q.lock().unwrap_or_else(|e| e.into_inner()).push(c);
        }));
        let mut undo = UndoManager::new(&doc);
        undo.set_merge_interval(0);
        // the app's list is the one with an end
        undo.set_max_undo_steps(1_000_000);
        undo.add_exclude_origin_prefix(SEED);
        Shared { doc, styles: Styles::default(), slot, undo, seen, _sub: sub, sent: VersionVector::default(), n: Default::default(), fresh: true }
    }

    /// A new id nobody else in the room makes.
    pub fn id(&self) -> String {
        self.n.set(self.n.get() + 1);
        format!("{}.{}", self.slot, self.n.get())
    }

    /// Commits what is no step of the person's.
    pub fn commit_seed(&self) {
        self.doc.set_next_commit_origin(SEED);
        self.doc.commit();
    }
    /// Commits what the person did.
    pub fn commit(&mut self) {
        let n = self.undo.undo_count();
        self.doc.commit();
        if self.fresh && self.undo.undo_count() != n {
            // until the app's next step what follows joins this one (where nobody else's came
            // between, so a step can be several of Loro's)
            self.fresh = false;
            self.undo.set_merge_interval(i64::MAX / 4);
        }
    }
    /// What the person does from here on is a new undo step.
    pub fn step(&mut self) {
        self.commit();
        self.apart();
    }
    fn apart(&mut self) {
        self.fresh = true;
        self.undo.set_merge_interval(0);
    }
    pub fn undo_count(&self) -> usize {
        self.undo.undo_count()
    }
    pub fn redo_count(&self) -> usize {
        self.undo.redo_count()
    }
    /// Takes the person's last step back, theirs alone; `changes` then has what that changed.
    pub fn undo(&mut self) -> LoroResult<bool> {
        self.commit();
        self.apart();
        self.undo.undo()
    }
    pub fn redo(&mut self) -> LoroResult<bool> {
        self.commit();
        self.apart();
        self.undo.redo()
    }

    /// Whether the text `name`, which the file has, is in the room (`found`).
    pub fn founded(&self, name: &str) -> bool {
        self.doc.oplog_vv().get(&founder(name)).is_some_and(|n| *n > 0)
    }
    /// A text of the file's put into the room when it is first needed there. Everybody makes the
    /// same change for it, by an author of the text's own: two who do it at once have done it once.
    pub fn found(&self, name: &str, r: &crate::rich::Rich) -> LoroResult<LoroText> {
        let text = self.doc.get_text(name);
        if !self.founded(name) {
            let d = LoroDoc::new();
            d.set_peer_id(founder(name))?;
            crate::rich::sync(&d, &Styles::default(), &d.get_text(name), 0, &Default::default(), r)?;
            // (it has to be somebody's change even when it is of nothing)
            if r.is_empty() {
                d.get_text(name).insert(0, " ")?;
                d.get_text(name).delete(0, 1)?;
            }
            d.commit();
            self.doc.import(&d.export(ExportMode::all_updates()).map_err(|e| LoroError::DecodeError(e.to_string().into()))?)?;
        }
        Ok(text)
    }

    /// Takes an update of the room's in. Err: it needs one that did not come.
    pub fn import(&mut self, update: &[u8]) -> LoroResult<()> {
        let st = self.doc.import(update)?;
        // what came the room has; what is ours stays to be sent, unless it came from there
        for (p, r) in st.success.iter() {
            let had = self.sent.get(p).copied().unwrap_or(0);
            self.sent.insert(*p, had.max(r.1));
        }
        if st.pending.is_some_and(|p| !p.is_empty()) {
            return Err(LoroError::DecodeError("an update that needs one that did not come".into()));
        }
        Ok(())
    }

    /// The person's changes not taken yet, for the room.
    pub fn outgoing(&mut self) -> Option<Vec<u8>> {
        self.doc.commit();
        let now = self.doc.oplog_vv();
        if now == self.sent {
            return None;
        }
        let u = self.doc.export(ExportMode::updates(&self.sent)).ok()?;
        self.sent = now;
        Some(u)
    }
    /// Something of the person's was not taken for the room yet.
    pub fn pending(&self) -> bool {
        self.sent.partial_cmp(&self.doc.oplog_vv()).is_none_or(|o| o == std::cmp::Ordering::Less)
    }
    pub fn vv(&self) -> VersionVector {
        self.doc.commit();
        self.doc.oplog_vv()
    }
    /// What the room has, or will with what was taken for it.
    pub fn sent_vv(&self) -> VersionVector {
        self.sent.clone()
    }
    pub fn sent_is(&mut self, vv: VersionVector) {
        self.sent = vv;
    }
    pub fn snapshot(&self) -> LoroResult<Vec<u8>> {
        self.doc.commit();
        self.doc.export(ExportMode::Snapshot).map_err(|e| LoroError::DecodeError(e.to_string().into()))
    }
    /// All of it is with the room already (its own first snapshot).
    pub fn all_sent(&mut self) {
        self.doc.commit();
        self.sent = self.doc.oplog_vv();
    }
    pub fn at(&self) -> Frontiers {
        self.doc.commit();
        self.doc.state_frontiers()
    }
    /// The document as it was then, apart from this one.
    pub fn as_of(&self, at: &Frontiers, slot: u32, peer: u64) -> LoroResult<Shared> {
        self.doc.commit();
        let d = self.doc.fork_at(at)?;
        d.set_peer_id(peer)?;
        Ok(Self::of(d, slot))
    }

    /// What imports and undos changed since the last call.
    pub fn changes(&self) -> Changes {
        let mut all = Changes::default();
        for c in std::mem::take(&mut *self.seen.lock().unwrap_or_else(|e| e.into_inner())) {
            all.then(c);
        }
        all
    }

    /// A place in a text that stays with its neighbours whatever others do.
    pub fn mark(&self, t: &LoroText, at: usize) -> Option<Vec<u8>> {
        t.get_cursor(at.min(t.len_unicode()), Side::Middle).map(|c| c.encode())
    }
    /// Where that place is now.
    pub fn place(&self, mark: &[u8]) -> Option<(ContainerID, usize)> {
        let c = Cursor::decode(mark).ok()?;
        let p = self.doc.get_cursor_pos(&c).ok()?;
        Some((c.container, p.current.pos))
    }
}

/// The author of a text of the file's (FNV-1a of its name).
fn founder(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)) >> 1
}

fn delta(d: &TextDelta) -> Delta {
    // Loro counts in UTF-16 units only for its own JS package; here it is characters
    match d {
        TextDelta::Retain { retain, attributes: None } => Delta::Keep(*retain),
        TextDelta::Retain { retain, .. } => Delta::Restyle(*retain),
        TextDelta::Insert { insert, .. } => Delta::Put(insert.chars().count()),
        TextDelta::Delete { delete } => Delta::Take(*delete),
    }
}

/// For units of `lens` characters each (paragraphs) and a change of their text: the groups of units
/// it touches (or `also` says so), each with the characters `from..to` it is now. `open`: a unit that
/// has no end of its own, so what is put in after it is still in it.
pub fn moved(lens: &[usize], change: &[Delta], also: impl Fn(usize) -> bool, open: impl Fn(usize) -> bool) -> Vec<(std::ops::Range<usize>, usize, usize)> {
    let n = lens.len();
    let mut dirty: Vec<bool> = (0..n).map(also).collect();
    let mut starts = vec![0; n + 1];
    for i in 0..n {
        starts[i + 1] = starts[i] + lens[i];
    }
    let total = starts[n];
    // the unit at character p (what is put in before a unit's first character is that unit's)
    let at = |p: usize| if p >= total { n.saturating_sub(1) } else { starts.partition_point(|s| *s <= p).saturating_sub(1) };
    let mut touch = |a: usize, b: usize| {
        if n > 0 {
            (at(a)..=at(b)).for_each(|i| dirty[i] = true);
        }
    };
    let (mut old, mut new_total) = (0usize, total);
    // (old place, characters put in there, characters taken out from there on), in order
    let mut moves: Vec<(usize, usize, usize)> = Vec::new();
    for c in change {
        match *c {
            Delta::Keep(k) => old += k,
            Delta::Restyle(k) => {
                touch(old, old + k.max(1) - 1);
                old += k;
            }
            Delta::Put(k) => {
                touch(old, old);
                moves.push((old, k, 0));
                new_total += k;
            }
            Delta::Take(k) => {
                touch(old, old + k);
                moves.push((old, 0, k));
                old += k;
                new_total = new_total.saturating_sub(k);
            }
        }
    }
    for i in (1..n).rev() {
        if dirty[i] && open(i - 1) {
            dirty[i - 1] = true;
        }
    }
    // where the old place `p` is: a unit that began right where something was put in begins before it
    let now = |p: usize| -> usize {
        let (mut plus, mut minus) = (0, 0);
        for &(o, put, take) in moves.iter().take_while(|m| m.0 < p) {
            plus += put;
            minus += take.min(p - o);
        }
        p + plus - minus
    };
    let mut groups = Vec::new();
    let mut i = 0;
    while i < n {
        if !dirty[i] {
            i += 1;
            continue;
        }
        let a = i;
        while i < n && dirty[i] {
            i += 1;
        }
        groups.push((a..i, now(starts[a]), if i == n { new_total } else { now(starts[i]) }));
    }
    if n == 0 && new_total > 0 {
        groups.push((0..0, 0, new_total));
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_changes_are_one() {
        use Delta::*;
        assert_eq!(after(&[Keep(3), Put(4)], &[Keep(5), Take(4)]), vec![Keep(3), Put(2), Take(2)]);
        assert_eq!(after(&[Take(2)], &[Put(1), Restyle(3)]), vec![Put(1), Take(2), Restyle(3)]);
        assert_eq!(after(&[Keep(10), Take(1)], &[Keep(2), Put(1)]), vec![Keep(2), Put(1), Keep(8), Take(1)]);
    }

    #[test]
    fn touched_units_and_where_they_are() {
        use Delta::*;
        let l = [5, 5, 5, 5];
        // typed in the second
        assert_eq!(moved(&l, &[Keep(7), Put(3)], |_| false, |_| false), vec![(1..2, 5, 13)]);
        // put in right before the third: the third's
        assert_eq!(moved(&l, &[Keep(10), Put(2)], |_| false, |_| false), vec![(2..3, 10, 17)]);
        // the first's end taken out: the second joins it
        assert_eq!(moved(&l, &[Keep(4), Take(1)], |_| false, |_| false), vec![(0..2, 0, 9)]);
        // the second has no end: what comes before the third is its
        assert_eq!(moved(&l, &[Keep(10), Put(2)], |_| false, |i| i == 1), vec![(1..3, 5, 17)]);
        // at the end, and something else in the first
        assert_eq!(moved(&l, &[Keep(20), Put(1)], |i| i == 0, |_| false), vec![(0..1, 0, 5), (3..4, 15, 21)]);
        // the whole third gone: the fourth stands where it was
        assert_eq!(moved(&l, &[Keep(10), Take(5)], |_| false, |_| false), vec![(2..4, 10, 15)]);
        assert_eq!(moved(&[], &[Put(4)], |_| false, |_| false), vec![(0..0, 0, 4)]);
        assert_eq!(moved(&l, &[Restyle(5)], |_| false, |_| false), vec![(0..1, 0, 5)]);
    }
}
