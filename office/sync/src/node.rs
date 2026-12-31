//! A model as a tree, written into Loro and read back: maps, lists of things with an identity,
//! stories (rich.rs) and values. An app says how its model is such a tree; everything its model
//! has goes over, also what a later version of the app adds.

use std::collections::BTreeMap;

use loro::{Container, LoroDoc, LoroMap, LoroMovableList, LoroResult, LoroText, ValueOrContainer};
use serde_json::Value;

use crate::rich::{self, Rich, Styles};
use crate::value::{from_loro, to_loro};

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Val(Value),
    Map(BTreeMap<String, Node>),
    List(Vec<Node>),
    Text(Rich),
}

impl Node {
    pub fn map(&self) -> Option<&BTreeMap<String, Node>> {
        match self {
            Node::Map(m) => Some(m),
            _ => None,
        }
    }
    /// What it is known by among its like: its `id`.
    fn id(&self) -> Option<String> {
        match self.map()?.get("id") {
            Some(Node::Val(v)) if !v.is_null() => Some(v.to_string()),
            _ => None,
        }
    }
}

pub struct Writer<'a> {
    pub doc: &'a LoroDoc,
    pub styles: &'a Styles,
}

impl Writer<'_> {
    pub fn put(&self, map: &LoroMap, key: &str, n: &Node) -> LoroResult<()> {
        match n {
            Node::Val(v) => map.insert(key, to_loro(v)),
            Node::Map(m) => self.fill_map(&map.insert_container(key, LoroMap::new())?, m),
            Node::List(l) => self.fill_list(&map.insert_container(key, LoroMovableList::new())?, l),
            Node::Text(t) => self.fill_text(&map.insert_container(key, LoroText::new())?, t),
        }
    }
    pub fn fill_map(&self, c: &LoroMap, m: &BTreeMap<String, Node>) -> LoroResult<()> {
        m.iter().try_for_each(|(k, v)| self.put(c, k, v))
    }
    fn fill_text(&self, c: &LoroText, t: &Rich) -> LoroResult<()> {
        rich::sync(self.doc, self.styles, c, 0, &Rich::default(), t).map(|_| ())
    }
    fn fill_list(&self, c: &LoroMovableList, l: &[Node]) -> LoroResult<()> {
        l.iter().enumerate().try_for_each(|(i, n)| self.insert(c, i, n))
    }
    fn insert(&self, c: &LoroMovableList, i: usize, n: &Node) -> LoroResult<()> {
        match n {
            Node::Val(v) => c.insert(i, to_loro(v)),
            Node::Map(m) => self.fill_map(&c.insert_container(i, LoroMap::new())?, m),
            Node::List(l) => self.fill_list(&c.insert_container(i, LoroMovableList::new())?, l),
            Node::Text(t) => self.fill_text(&c.insert_container(i, LoroText::new())?, t),
        }
    }
    fn set(&self, c: &LoroMovableList, i: usize, n: &Node) -> LoroResult<()> {
        match n {
            Node::Val(v) => c.set(i, to_loro(v)),
            Node::Map(m) => self.fill_map(&c.set_container(i, LoroMap::new())?, m),
            Node::List(l) => self.fill_list(&c.set_container(i, LoroMovableList::new())?, l),
            Node::Text(t) => self.fill_text(&c.set_container(i, LoroText::new())?, t),
        }
    }

    /// The map that reads `old` made to read `new`.
    pub fn sync_map(&self, c: &LoroMap, old: &BTreeMap<String, Node>, new: &BTreeMap<String, Node>) -> LoroResult<bool> {
        let mut did = false;
        for (k, n) in new {
            match old.get(k) {
                Some(o) if o == n => {}
                Some(o) => {
                    did = true;
                    if !self.deeper(c.get(k), o, n)? {
                        self.put(c, k, n)?;
                    }
                }
                None => {
                    did = true;
                    self.put(c, k, n)?;
                }
            }
        }
        for k in old.keys().filter(|k| !new.contains_key(*k)) {
            did = true;
            c.delete(k)?;
        }
        Ok(did)
    }

    /// Changes the container there in place when it is of the new one's kind: false when it is not.
    fn deeper(&self, there: Option<ValueOrContainer>, o: &Node, n: &Node) -> LoroResult<bool> {
        let Some(ValueOrContainer::Container(c)) = there else { return Ok(false) };
        match (c, o, n) {
            (Container::Map(c), Node::Map(o), Node::Map(n)) => self.sync_map(&c, o, n)?,
            (Container::MovableList(c), Node::List(o), Node::List(n)) => self.sync_list(&c, o, n)?,
            (Container::Text(c), Node::Text(o), Node::Text(n)) => rich::sync(self.doc, self.styles, &c, 0, o, n)?,
            _ => return Ok(false),
        };
        Ok(true)
    }

    pub fn sync_list(&self, c: &LoroMovableList, old: &[Node], new: &[Node]) -> LoroResult<bool> {
        if old == new {
            return Ok(false);
        }
        let from = pair(old, new);
        // the ones that went, from the end
        let mut there: Vec<usize> = (0..old.len()).collect();
        for i in (0..old.len()).rev() {
            if !from.contains(&Some(i)) {
                c.delete(i, 1)?;
                there.remove(i);
            }
        }
        for (i, n) in new.iter().enumerate() {
            match from[i] {
                Some(o) => {
                    let at = there.iter().position(|x| *x == o).unwrap_or(i);
                    if at != i {
                        c.mov(at, i)?;
                        let x = there.remove(at);
                        there.insert(i, x);
                    }
                    if &old[o] != n && !self.deeper(c.get(i), &old[o], n)? {
                        self.set(c, i, n)?;
                    }
                }
                None => {
                    self.insert(c, i, n)?;
                    there.insert(i, usize::MAX);
                }
            }
        }
        Ok(true)
    }
}

/// For each of `new` the one of `old` it was: by id; without ids by being the same, and what is left
/// between two such by its place.
pub fn pair(old: &[Node], new: &[Node]) -> Vec<Option<usize>> {
    let ids = |l: &[Node]| l.iter().map(Node::id).collect::<Option<Vec<_>>>();
    if let (Some(o), Some(n)) = (ids(old), ids(new)) {
        let mut by: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (i, k) in o.iter().enumerate().rev() {
            by.entry(k).or_default().push(i);
        }
        return n.iter().map(|k| by.get_mut(k.as_str()).and_then(Vec::pop)).collect();
    }
    pair_by(old.len(), new.len(), |a, b| old[a] == new[b], |a, b| std::mem::discriminant(&old[a]) == std::mem::discriminant(&new[b]))
}

/// The same for anything two of which can be the same, or merely alike (one the other changed).
/// What is paired keeps its order.
pub fn pair_by(old: usize, new: usize, same: impl Fn(usize, usize) -> bool, alike: impl Fn(usize, usize) -> bool) -> Vec<Option<usize>> {
    let mut out = vec![None; new];
    let short = old.min(new);
    let pre = (0..short).take_while(|&i| same(i, i)).count();
    let suf = (0..short - pre).take_while(|&i| same(old - 1 - i, new - 1 - i)).count();
    for (i, x) in out.iter_mut().enumerate().take(pre) {
        *x = Some(i);
    }
    for i in 0..suf {
        out[new - 1 - i] = Some(old - 1 - i);
    }
    // between: the same ones in order, looked for near by
    let (mut a, mut b) = (pre, pre);
    let (ea, eb) = (old - suf, new - suf);
    let mut anchors = Vec::new();
    while a < ea && b < eb {
        let mut hit = None;
        'near: for d in 0..(ea - a + eb - b).min(400) {
            for i in 0..=d {
                let (x, y) = (a + i, b + d - i);
                if x < ea && y < eb && same(x, y) {
                    hit = Some((x, y));
                    break 'near;
                }
            }
        }
        let Some((x, y)) = hit else { break };
        anchors.push((x, y));
        a = x + 1;
        b = y + 1;
    }
    for &(x, y) in &anchors {
        out[y] = Some(x);
    }
    // what is left between two anchors: by place
    let (mut a, mut b) = (pre, pre);
    anchors.push((ea, eb));
    for (x, y) in anchors {
        let (mut i, mut j) = (a, b);
        while i < x && j < y {
            if alike(i, j) {
                out[j] = Some(i);
                i += 1;
                j += 1;
            } else if x - i > y - j {
                i += 1;
            } else {
                j += 1;
            }
        }
        a = x + 1;
        b = y + 1;
    }
    out
}

pub fn read(c: &ValueOrContainer) -> Node {
    match c {
        ValueOrContainer::Value(v) => Node::Val(from_loro(v)),
        ValueOrContainer::Container(Container::Map(m)) => Node::Map(read_map(m)),
        ValueOrContainer::Container(Container::MovableList(l)) => Node::List((0..l.len()).filter_map(|i| l.get(i)).map(|x| read(&x)).collect()),
        ValueOrContainer::Container(Container::Text(t)) => Node::Text(rich::read(t, None)),
        ValueOrContainer::Container(_) => Node::Val(Value::Null),
    }
}

pub fn read_map(m: &LoroMap) -> BTreeMap<String, Node> {
    let mut out = BTreeMap::new();
    m.for_each(|k, v| {
        out.insert(k.to_string(), read(&v));
    });
    out
}
