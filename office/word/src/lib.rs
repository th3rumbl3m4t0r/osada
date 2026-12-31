//! WordCraft's document as a Loro document. A story (the body, a header, a note, a table cell) is
//! one text (`osada_sync::rich`): a paragraph's end carries its properties, a picture or a field is
//! a character whose attribute names its record in `objs`, a table one whose attribute names its
//! map in `tables`. Everything else is records (`osada_sync::rows`). What the model has goes over
//! by its serde names, so a field a later WordCraft adds needs nothing here.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use osada_sync::loro::{Container, ContainerID, ContainerTrait, LoroMap, LoroMovableList, LoroResult, LoroText, ValueOrContainer};
use osada_sync::node::pair_by;
use osada_sync::rich::{self, plain, Attrs, Rich, OBJ, PARA, TABLE};
use osada_sync::rows::{self, child, fields, in_order, lenient, ordered, record, Fields, Rows};
use osada_sync::shared::{moved, Changes, Shared};
use serde_json::{json, Value};
use wordcraft_doc::para::InlineObject;
use wordcraft_doc::{Block, Blocks, Cell, CharProps, Document, Paragraph, Part, Path, Pos, Row, Run, StoryRef, StyleSheet, Table};

mod app;
mod comments;
pub use app::{app_id, frame, hosted, others, tick};
#[cfg(target_arch = "wasm32")]
pub use osada_host::web::ticker;

/// The model's shape in Loro: a client with another can't join.
pub const SHAPE: u32 = 1;

/// A paragraph or table of a story, as it is in the text.
struct Unit {
    block: Arc<Block>,
    /// Its characters in the text, its end too when that is there.
    chars: usize,
    /// Its paragraph's end is in the text (after two people's changes met it may not be, before a
    /// table or at the end; the model shows a paragraph there all the same).
    ended: bool,
    objs: Vec<String>,
    table: Option<TableAt>,
}

struct Story {
    text: LoroText,
    units: Vec<Unit>,
}

struct TableAt {
    key: String,
    map: LoroMap,
    props: Fields,
    list: LoroMovableList,
    rows: Vec<RowAt>,
}

struct RowAt {
    map: LoroMap,
    props: Fields,
    list: LoroMovableList,
    cells: Vec<CellAt>,
}

struct CellAt {
    map: LoroMap,
    props: Fields,
    story: Story,
}

/// The collections of records.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Coll {
    /// What there is one of: settings, the last section, the style sheet's defaults…
    One,
    Styles,
    Abstracts,
    Nums,
    Comments,
    Sources,
    Props,
    Parts,
    Revisions,
    Media,
    Kept,
}

impl Coll {
    /// Revisions first: the others name them. With them what is no step of the person's.
    const ALL: [(Coll, &'static str); 11] = [
        (Coll::Revisions, "revisions"),
        (Coll::Media, "media"),
        (Coll::Kept, "passthrough"),
        (Coll::One, "one"),
        (Coll::Styles, "styles"),
        (Coll::Abstracts, "abstracts"),
        (Coll::Nums, "nums"),
        (Coll::Comments, "comments"),
        (Coll::Sources, "sources"),
        (Coll::Props, "customProps"),
        (Coll::Parts, "parts"),
    ];
}

/// The document as the room has it, and the model it was made of.
pub struct Word {
    body: Story,
    parts: BTreeMap<u32, Story>,
    colls: BTreeMap<Coll, Rows>,
    shown: Document,
    /// The room's name for each of the model's revisions, by their place in it.
    revs: Vec<String>,
    /// The same before this `out`, when the model has others at those places now.
    revs_were: Option<Vec<String>>,
    rev_at: HashMap<String, u32>,
    /// Objects' records as last written or read.
    objs: HashMap<String, Fields>,
    /// Objects and tables that are in the text at two places.
    twice: HashSet<String>,
    /// Pictures the room needs from us: hash and bytes.
    pub uploads: Vec<(String, Arc<Vec<u8>>)>,
    /// Pictures we need from the room, by hash.
    pub wanted: HashSet<String>,
    blobs: HashMap<String, Arc<Vec<u8>>>,
    pub others: osada_host::Who,
}

pub fn hash(b: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

fn some<T: serde::de::DeserializeOwned + Default>(f: Fields) -> T {
    lenient(f).unwrap_or_default()
}

// ---- values ----------------------------------------------------------------------------------

/// Every `rev` in a value (an index into the model's revisions) as another thing.
fn each_rev(v: &mut Value, f: &dyn Fn(&Value) -> Option<Value>) {
    match v {
        Value::Object(m) => {
            for (k, v) in m.iter_mut() {
                if k == "rev" {
                    if let Some(n) = f(v) {
                        *v = n;
                    }
                } else {
                    each_rev(v, f);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|v| each_rev(v, f)),
        _ => {}
    }
}

impl Word {
    fn out_rev(&self, v: &Value) -> Option<Value> {
        let i = v.as_u64()? as usize;
        Some(Value::from(self.revs.get(i).cloned().unwrap_or_default()))
    }
    fn in_rev(&self, v: &Value) -> Option<Value> {
        // a revision nobody has: past the last, as the model reads one that isn't there
        Some(Value::from(self.rev_at.get(v.as_str()?).copied().unwrap_or(u32::MAX)))
    }
    fn out_fields(&self, mut f: Fields) -> Fields {
        f.values_mut().for_each(|v| each_rev(v, &|v| self.out_rev(v)));
        f
    }
    fn in_fields(&self, mut f: Fields) -> Fields {
        f.values_mut().for_each(|v| each_rev(v, &|v| self.in_rev(v)));
        f
    }

    fn char_attrs(&self, p: &CharProps, prefix: &str, into: &mut BTreeMap<String, Value>) {
        for (k, v) in self.out_fields(fields(p)) {
            let v = if k == "ins" || k == "del" { self.out_rev(&v).unwrap_or(v) } else { v };
            into.insert(format!("{prefix}{k}"), v);
        }
    }
    fn char_props(&self, a: &BTreeMap<String, Value>, prefix: &str) -> CharProps {
        let mut m = Fields::new();
        for (k, v) in a {
            if let Some(k) = k.strip_prefix(prefix) {
                m.insert(k.into(), if k == "ins" || k == "del" { self.in_rev(v).unwrap_or(Value::Null) } else { v.clone() });
            }
        }
        if m.is_empty() {
            return CharProps::default();
        }
        some(self.in_fields(m))
    }

    /// A paragraph as its characters, its end with its properties.
    fn rich_para(&self, p: &Paragraph, objs: &[String], ended: bool, out: &mut Rich) {
        let mut k = 0;
        let mut at = 0;
        for r in &p.runs {
            let end = (at + r.len).min(p.text.len());
            let Some(t) = p.text.get(at..end) else { break };
            at = end;
            let mut m = BTreeMap::new();
            self.char_attrs(&r.props, "c/", &mut m);
            rich_text(t, &Arc::new(m), objs, &mut k, out);
        }
        if let Some(t) = p.text.get(at..).filter(|t| !t.is_empty()) {
            rich_text(t, &Attrs::default(), objs, &mut k, out);
        }
        if ended {
            let mut m = BTreeMap::new();
            for (k, v) in self.out_fields(fields(&p.props)) {
                m.insert(format!("p/{k}"), v);
            }
            self.char_attrs(&p.mark, "pm/", &mut m);
            if let Some(s) = &p.section {
                for (k, v) in self.out_fields(fields(&**s)) {
                    m.insert(format!("ps/{k}"), v);
                }
                m.insert("ps/".into(), json!(true));
            }
            out.push(&PARA.to_string(), &Arc::new(m));
        }
    }
    fn rich_unit(&self, u: &Unit, out: &mut Rich) {
        match (&*u.block, &u.table) {
            (Block::Para(p), _) => self.rich_para(p, &u.objs, u.ended, out),
            (Block::Table(_), t) => {
                let key = t.as_ref().map_or("", |t| t.key.as_str());
                out.push(&TABLE.to_string(), &Arc::new([("t".to_string(), Value::from(key))].into()));
            }
        }
    }
}

fn rich_text(t: &str, a: &Attrs, objs: &[String], k: &mut usize, out: &mut Rich) {
    let mut from = 0;
    for (i, c) in t.char_indices() {
        if c == OBJ {
            out.push(&t[from..i].chars().map(plain).collect::<String>(), a);
            let mut m = (**a).clone();
            m.insert("o".into(), Value::from(objs.get(*k).cloned().unwrap_or_default()));
            out.push(&OBJ.to_string(), &Arc::new(m));
            *k += 1;
            from = i + c.len_utf8();
        }
    }
    out.push(&t[from..].chars().map(plain).collect::<String>(), a);
}

fn para_objs(b: &Block) -> &[InlineObject] {
    match b {
        Block::Para(p) => &p.objects,
        Block::Table(_) => &[],
    }
}

// ---- from the model to the room ----------------------------------------------------------------

/// Lets `out[i]`'s old element (by `from`) through and takes the others out of the list.
fn drop_gone<T>(list: &LoroMovableList, there: &mut [Option<T>], from: &[Option<usize>]) -> LoroResult<bool> {
    let mut did = false;
    for i in (0..there.len()).rev() {
        if !from.contains(&Some(i)) {
            list.delete(i, 1)?;
            there[i] = None;
            did = true;
        }
    }
    Ok(did)
}

impl Word {
    fn story_out(&mut self, sh: &Shared, st: &mut Story, new: &[Arc<Block>]) -> LoroResult<bool> {
        let n = st.units.len();
        let pre = st.units.iter().zip(new).take_while(|(u, b)| Arc::ptr_eq(&u.block, b)).count();
        let suf = st.units[pre..].iter().rev().zip(new[pre..].iter().rev()).take_while(|(u, b)| Arc::ptr_eq(&u.block, b)).count();
        if pre + suf == n && n == new.len() {
            return Ok(false);
        }
        let at: usize = st.units[..pre].iter().map(|u| u.chars).sum();
        let mut mid: Vec<Unit> = st.units.splice(pre..n - suf, []).collect();
        let now = &new[pre..new.len() - suf];
        let mut did = false;

        let mut old_text = Rich::default();
        let swap = |w: &mut Word| {
            if let Some(were) = &mut w.revs_were {
                std::mem::swap(were, &mut w.revs);
            }
        };
        swap(self);
        mid.iter().for_each(|u| self.rich_unit(u, &mut old_text));
        swap(self);

        // objects: the same one, or the one it was made of, keeps its name
        let old_objs: Vec<(String, InlineObject)> = mid.iter().flat_map(|u| u.objs.iter().cloned().zip(para_objs(&u.block).iter().cloned())).collect();
        let new_objs: Vec<&InlineObject> = now.iter().flat_map(|b| para_objs(b)).collect();
        let was = pair_by(old_objs.len(), new_objs.len(), |a, b| old_objs[a].1 == *new_objs[b], |a, b| std::mem::discriminant(&old_objs[a].1) == std::mem::discriminant(new_objs[b]));
        let root = sh.doc.get_map("objs");
        let mut names = Vec::with_capacity(new_objs.len());
        for (i, o) in new_objs.iter().enumerate() {
            let name = was[i].map(|w| old_objs[w].0.clone()).unwrap_or_else(|| sh.id());
            if was[i].is_none_or(|w| old_objs[w].1 != **o) {
                let f = self.out_fields(fields(*o));
                let old = self.objs.get(&name).cloned().unwrap_or_default();
                if f != old {
                    rows::write_fields(&child(&root, &name)?, &old, &f)?;
                    self.objs.insert(name.clone(), f);
                    did = true;
                }
            }
            names.push(name);
        }
        // tables: likewise
        let mut old_tables: Vec<Option<(TableAt, Arc<Block>)>> = Vec::new();
        for u in &mut mid {
            if let Some(t) = u.table.take() {
                old_tables.push(Some((t, u.block.clone())));
            }
        }
        let new_tables: Vec<&Arc<Block>> = now.iter().filter(|b| b.as_table().is_some()).collect();
        let was = pair_by(
            old_tables.len(),
            new_tables.len(),
            |a, b| old_tables[a].as_ref().is_some_and(|o| Arc::ptr_eq(&o.1, new_tables[b]) || o.1 == *new_tables[b]),
            |_, _| true,
        );
        let mut tables = Vec::new();
        for (i, b) in new_tables.iter().enumerate() {
            let Some(t) = b.as_table() else { continue };
            let at = match was[i].and_then(|w| old_tables[w].take()) {
                Some((mut at, old)) => {
                    if !Arc::ptr_eq(&old, b) {
                        did |= self.table_out(sh, &mut at, t)?;
                    }
                    at
                }
                None => {
                    did = true;
                    let key = sh.id();
                    let map = child(&sh.doc.get_map("tables"), &key)?;
                    let list = map.insert_container("rows", LoroMovableList::new())?;
                    let mut at = TableAt { key, map, props: Fields::new(), list, rows: Vec::new() };
                    self.table_out(sh, &mut at, t)?;
                    at
                }
            };
            tables.push(at);
        }

        let mut names = names.into_iter();
        let mut tables = tables.into_iter();
        let mut units = Vec::with_capacity(now.len());
        let mut new_text = Rich::default();
        for b in now {
            let mut u = Unit { block: b.clone(), chars: 1, ended: true, objs: names.by_ref().take(para_objs(b).len()).collect(), table: None };
            match &**b {
                Block::Table(_) => u.table = tables.next(),
                Block::Para(p) => u.chars = p.text.chars().count() + 1,
            }
            self.rich_unit(&u, &mut new_text);
            units.push(u);
        }
        did |= rich::sync(&sh.doc, &sh.styles, &st.text, at, &old_text, &new_text)?;
        st.units.splice(pre..pre, units);
        Ok(did)
    }

    fn story_new(&mut self, sh: &Shared, text: LoroText, blocks: &[Arc<Block>]) -> LoroResult<Story> {
        let mut st = Story { text, units: Vec::new() };
        self.story_out(sh, &mut st, blocks)?;
        Ok(st)
    }

    fn table_out(&mut self, sh: &Shared, at: &mut TableAt, t: &Table) -> LoroResult<bool> {
        let props = self.out_fields(spread(fields(&Table { props: t.props.clone(), grid: t.grid.clone(), rows: Vec::new(), controls: t.controls.clone() }), "rows"));
        let mut did = rows::write_fields(&child(&at.map, "props")?, &at.props, &props)?;
        at.props = props;
        let new_props: Vec<Fields> =
            t.rows.iter().map(|r| self.out_fields(spread(fields(&Row { props: r.props.clone(), cells: Vec::new(), controls: r.controls.clone() }), "cells"))).collect();
        let same = |o: &RowAt, i: usize| {
            let r = &t.rows[i];
            o.props == new_props[i] && o.cells.len() == r.cells.len() && o.cells.iter().zip(&r.cells).all(|(a, c)| same_blocks(&a.story, &c.blocks))
        };
        let from = pair_by(at.rows.len(), t.rows.len(), |a, b| same(&at.rows[a], b), |_, _| true);
        let mut there: Vec<Option<RowAt>> = std::mem::take(&mut at.rows).into_iter().map(Some).collect();
        did |= drop_gone(&at.list, &mut there, &from)?;
        // what is paired keeps its order, so what is left stands as the new ones want it
        for (i, r) in t.rows.iter().enumerate() {
            let mut row = match from[i].and_then(|o| there[o].take()) {
                Some(row) => row,
                None => {
                    did = true;
                    let map = at.list.insert_container(i, LoroMap::new())?;
                    let list = map.insert_container("cells", LoroMovableList::new())?;
                    RowAt { map, props: Fields::new(), list, cells: Vec::new() }
                }
            };
            did |= rows::write_fields(&child(&row.map, "props")?, &row.props, &new_props[i])?;
            row.props.clone_from(&new_props[i]);
            did |= self.cells_out(sh, &mut row, r)?;
            at.rows.push(row);
        }
        Ok(did)
    }

    fn cells_out(&mut self, sh: &Shared, at: &mut RowAt, r: &Row) -> LoroResult<bool> {
        let new_props: Vec<Fields> =
            r.cells.iter().map(|c| self.out_fields(spread(fields(&Cell { props: c.props.clone(), blocks: Vec::new(), controls: c.controls.clone() }), "blocks"))).collect();
        let from = pair_by(at.cells.len(), r.cells.len(), |a, b| at.cells[a].props == new_props[b] && same_blocks(&at.cells[a].story, &r.cells[b].blocks), |_, _| true);
        let mut there: Vec<Option<CellAt>> = std::mem::take(&mut at.cells).into_iter().map(Some).collect();
        let mut did = drop_gone(&at.list, &mut there, &from)?;
        for (i, c) in r.cells.iter().enumerate() {
            let mut cell = match from[i].and_then(|o| there[o].take()) {
                Some(mut cell) => {
                    did |= self.story_out(sh, &mut cell.story, &c.blocks)?;
                    cell
                }
                None => {
                    did = true;
                    let map = at.list.insert_container(i, LoroMap::new())?;
                    let text = map.insert_container("text", LoroText::new())?;
                    CellAt { map, props: Fields::new(), story: self.story_new(sh, text, &c.blocks)? }
                }
            };
            did |= rows::write_fields(&child(&cell.map, "props")?, &cell.props, &new_props[i])?;
            cell.props.clone_from(&new_props[i]);
            at.cells.push(cell);
        }
        Ok(did)
    }
}

fn same_blocks(st: &Story, b: &[Arc<Block>]) -> bool {
    st.units.len() == b.len() && st.units.iter().zip(b).all(|(u, b)| Arc::ptr_eq(&u.block, b) || u.block == *b)
}

/// A table's, row's or cell's fields without what is in it (`inner`), each of its `props` one of
/// its own: `p/<name>`.
fn spread(mut f: Fields, inner: &str) -> Fields {
    f.remove(inner);
    if let Some(Value::Object(m)) = f.remove("props") {
        f.extend(m.into_iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (format!("p/{k}"), v)));
    }
    f
}
fn gather<T: serde::de::DeserializeOwned + Default>(f: Fields, inner: &str) -> T {
    let whole = |f: &Fields| {
        let mut out = Fields::from([(inner.to_string(), json!([]))]);
        let mut props = serde_json::Map::new();
        for (k, v) in f {
            match k.strip_prefix("p/") {
                Some(k) => props.insert(k.into(), v.clone()),
                None => out.insert(k.clone(), v.clone()),
            };
        }
        out.insert("props".into(), Value::Object(props));
        record::<T>(&out)
    };
    if let Some(t) = whole(&f) {
        return t;
    }
    // without the one that doesn't fit
    f.keys().find_map(|k| {
        let mut g = f.clone();
        g.remove(k);
        whole(&g)
    }).unwrap_or_default()
}

// ---- the records --------------------------------------------------------------------------------

type Store = BTreeMap<String, Arc<Vec<u8>>>;

fn same_store(a: &Store, b: &Store) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|((k, a), (l, b))| k == l && (Arc::ptr_eq(a, b) || a == b))
}

/// Whether the model's part a collection is made of is as it was.
fn same_coll(c: Coll, a: &Document, b: &Document) -> bool {
    let sheet = Arc::ptr_eq(&a.styles, &b.styles) || a.styles == b.styles;
    match c {
        Coll::One => {
            sheet
                && a.last_section == b.last_section
                && a.settings == b.settings
                && a.core == b.core
                && a.footnote_separators == b.footnote_separators
                && a.endnote_separators == b.endnote_separators
                && a.glossary == b.glossary
                && a.fit_state == b.fit_state
        }
        Coll::Styles => sheet,
        Coll::Abstracts | Coll::Nums => Arc::ptr_eq(&a.numbering, &b.numbering) || a.numbering == b.numbering,
        Coll::Comments => a.comments == b.comments,
        Coll::Sources => a.sources == b.sources,
        Coll::Props => a.custom_props == b.custom_props,
        Coll::Parts => a.parts.len() == b.parts.len() && a.parts.iter().zip(&b.parts).all(|((i, a), (j, b))| i == j && a.kind == b.kind && a.body == b.body),
        Coll::Revisions => a.revisions == b.revisions,
        Coll::Media => same_store(&a.media, &b.media),
        Coll::Kept => same_store(&a.passthrough, &b.passthrough),
    }
}

impl Word {
    fn rows_of(&mut self, sh: &Shared, c: Coll, d: &Document) -> Rows {
        if c == Coll::Revisions {
            self.revs_were = Some(self.revs.clone());
            for id in self.revs.drain(d.revisions.len().min(self.revs.len())..) {
                self.rev_at.remove(&id);
            }
            // another document in its place (a comparison, a letter merged) has others under the same
            // numbers, one changed in place is the same one
            let there: HashSet<*const Block> = self.shown.body.iter().map(Arc::as_ptr).collect();
            if !d.body.iter().any(|b| there.contains(&Arc::as_ptr(b))) {
                for i in 0..self.revs.len() {
                    if self.colls.get(&c).and_then(|r| r.get(&self.revs[i])) != Some(&fields(&d.revisions[i])) {
                        let id = sh.id();
                        self.rev_at.remove(&self.revs[i]);
                        self.rev_at.insert(id.clone(), i as u32);
                        self.revs[i] = id;
                    }
                }
            }
            while self.revs.len() < d.revisions.len() {
                let id = sh.id();
                self.rev_at.insert(id.clone(), self.revs.len() as u32);
                self.revs.push(id);
            }
        }
        let none = Rows::new();
        let old = self.colls.get(&c).unwrap_or(&none);
        match c {
            Coll::One => {
                let mut sheet = fields(&StyleSheet { styles: Vec::new(), ..(*d.styles).clone() });
                sheet.remove("styles");
                let notes = [("footnote", json!(d.footnote_separators)), ("endnote", json!(d.endnote_separators)), ("glossary", json!(d.glossary)), ("fit", json!(d.fit_state))];
                [
                    ("section", fields(&d.last_section)),
                    ("settings", fields(&d.settings)),
                    ("core", fields(&d.core)),
                    ("sheet", sheet),
                    ("notes", notes.into_iter().map(|(k, v)| (k.to_string(), v)).collect()),
                ]
                .into_iter()
                .map(|(k, f)| (k.to_string(), self.out_fields(f)))
                .collect()
            }
            Coll::Styles => ordered(old, d.styles.styles.iter().map(|s| (s.id.clone(), self.out_fields(fields(s)))).collect()),
            Coll::Abstracts => ordered(old, d.numbering.abstracts.iter().map(|a| (a.id.to_string(), fields(a))).collect()),
            Coll::Nums => ordered(old, d.numbering.nums.iter().map(|a| (a.id.to_string(), fields(a))).collect()),
            Coll::Comments => d.comments.iter().map(|(i, c)| (i.to_string(), fields(c))).collect(),
            Coll::Sources => ordered(old, d.sources.iter().map(|s| (s.tag.clone(), fields(s))).collect()),
            Coll::Props => ordered(old, d.custom_props.iter().map(|s| (s.name.clone(), fields(s))).collect()),
            Coll::Parts => d
                .parts
                .iter()
                .map(|(i, p)| {
                    let mut f = fields(&Part { kind: p.kind, blocks: Vec::new(), body: p.body });
                    f.remove("blocks");
                    (i.to_string(), f)
                })
                .collect(),
            Coll::Revisions => {
                let mut rows = old.clone();
                rows.extend(self.revs.iter().zip(&d.revisions).map(|(k, r)| (k.clone(), fields(r))));
                rows
            }
            Coll::Media | Coll::Kept => {
                let (store, was) = if c == Coll::Media { (&d.media, &self.shown.media) } else { (&d.passthrough, &self.shown.passthrough) };
                let mut rows = old.clone();
                for (k, b) in store {
                    if rows.contains_key(k) && was.get(k).is_some_and(|w| Arc::ptr_eq(w, b)) {
                        continue;
                    }
                    let h = hash(b);
                    if self.blobs.insert(h.clone(), b.clone()).is_none() {
                        self.uploads.push((h.clone(), b.clone()));
                    }
                    rows.insert(k.clone(), [("h".to_string(), json!(h)), ("n".into(), json!(b.len()))].into());
                }
                rows
            }
        }
    }

    fn colls_out(&mut self, sh: &Shared, d: &Document, all: bool) -> LoroResult<bool> {
        let mut did = false;
        for (c, name) in Coll::ALL {
            if !all && same_coll(c, &self.shown, d) {
                continue;
            }
            let new = self.rows_of(sh, c, d);
            let old = self.colls.remove(&c).unwrap_or_default();
            // what somebody else may still show stays, also when who brought it takes that back: a
            // revision, a picture
            let stays = matches!(c, Coll::Revisions | Coll::Media | Coll::Kept);
            let wrote = rows::write(&sh.doc.get_map(name), &old, &new, !stays)?;
            if wrote && stays {
                sh.commit_seed();
            }
            did |= wrote;
            self.colls.insert(c, new);
        }
        Ok(did)
    }

    fn parts_out(&mut self, sh: &Shared, d: &Document) -> LoroResult<bool> {
        let mut did = false;
        let texts = sh.doc.get_map("partText");
        // the text of one that is gone stays, for whoever undoes that; its record is gone
        let before = self.parts.len();
        self.parts.retain(|i, _| d.parts.contains_key(i));
        did |= before != self.parts.len();
        for (i, p) in &d.parts {
            let st = match self.parts.remove(i) {
                Some(mut st) => {
                    did |= self.story_out(sh, &mut st, &p.blocks)?;
                    st
                }
                None => {
                    did = true;
                    // the id of one that was taken out may come again: a new text then
                    let text = texts.insert_container(&i.to_string(), LoroText::new())?;
                    self.story_new(sh, text, &p.blocks)?
                }
            };
            self.parts.insert(*i, st);
        }
        Ok(did)
    }

    fn empty(sh: &Shared) -> Word {
        Word {
            body: Story { text: sh.doc.get_text("body"), units: Vec::new() },
            parts: BTreeMap::new(),
            colls: BTreeMap::new(),
            shown: { let mut d = Document::new(); d.body.clear(); d },
            revs: Vec::new(),
            revs_were: None,
            rev_at: HashMap::new(),
            objs: HashMap::new(),
            twice: HashSet::new(),
            others: Default::default(),
            uploads: Vec::new(),
            wanted: HashSet::new(),
            blobs: HashMap::new(),
        }
    }

    fn body_out(&mut self, sh: &Shared, d: &Document) -> LoroResult<bool> {
        let mut body = std::mem::replace(&mut self.body, Story { text: sh.doc.get_text("body"), units: Vec::new() });
        let r = self.story_out(sh, &mut body, &d.body);
        self.body = body;
        r
    }

    /// The document written into an empty room. Its pictures are in the file everyone begins with.
    pub fn seed(sh: &Shared, d: &Document) -> LoroResult<Word> {
        let mut w = Word::empty(sh);
        w.colls_out(sh, d, true)?;
        w.body_out(sh, d)?;
        w.parts_out(sh, d)?;
        w.shown = d.clone();
        w.uploads.clear();
        sh.commit_seed();
        Ok(w)
    }

    /// The document is as the room's was last taken over.
    pub fn is(&self, d: &Document) -> bool {
        let same = |a: &Blocks, b: &Blocks| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| Arc::ptr_eq(a, b) || a == b);
        same(&self.shown.body, &d.body) && Coll::ALL.iter().all(|(c, _)| same_coll(*c, &self.shown, d)) && self.shown.parts.iter().all(|(i, s)| d.parts.get(i).is_some_and(|p| same(&s.blocks, &p.blocks)))
    }

    /// What the person changed since, written into the room's document. False: nothing.
    pub fn out(&mut self, sh: &Shared, d: &Document) -> LoroResult<bool> {
        let mut did = self.colls_out(sh, d, false)?;
        did |= self.body_out(sh, d)?;
        did |= self.parts_out(sh, d)?;
        self.revs_were = None;
        self.shown = d.clone();
        Ok(did)
    }
}

// ---- from the room to the model -------------------------------------------------------------------

fn as_map(v: Option<ValueOrContainer>) -> Option<LoroMap> {
    match v {
        Some(ValueOrContainer::Container(Container::Map(m))) => Some(m),
        _ => None,
    }
}
fn as_list(v: Option<ValueOrContainer>) -> Option<LoroMovableList> {
    match v {
        Some(ValueOrContainer::Container(Container::MovableList(m))) => Some(m),
        _ => None,
    }
}
fn as_text(v: Option<ValueOrContainer>) -> Option<LoroText> {
    match v {
        Some(ValueOrContainer::Container(Container::Text(m))) => Some(m),
        _ => None,
    }
}
fn props_in(m: &LoroMap) -> Fields {
    as_map(m.get("props")).map(|m| rows::read_fields(&m)).unwrap_or_default()
}
/// A key of the root map `name` has another value now.
fn replaced(ch: &Changes, root: &LoroMap, key: &str) -> bool {
    ch.maps.get(&root.id()).is_some_and(|m| m.contains(key))
}

/// What changed, with the objects and tables that did wherever they are: one in a table's cell is
/// kept next to the table, not in it.
struct Hot<'a> {
    ch: &'a Changes,
    objs: HashSet<String>,
    tables: HashSet<String>,
}

impl Hot<'_> {
    fn new<'a>(sh: &Shared, ch: &'a Changes) -> Hot<'a> {
        Hot { ch, objs: ch.under(&sh.doc, "objs"), tables: ch.under(&sh.doc, "tables") }
    }
    fn story(&self, s: &Story) -> bool {
        self.ch.texts.contains_key(&s.text.id()) || s.units.iter().any(|u| self.unit(u))
    }
    fn unit(&self, u: &Unit) -> bool {
        u.objs.iter().any(|o| self.objs.contains(o)) || u.table.as_ref().is_some_and(|t| self.table(t))
    }
    fn table(&self, t: &TableAt) -> bool {
        self.tables.contains(&t.key) || t.rows.iter().any(|r| self.row(r))
    }
    fn row(&self, r: &RowAt) -> bool {
        self.ch.touches(&r.map) || r.cells.iter().any(|c| self.story(&c.story))
    }
}

/// What was there where a story's units are read again, to keep what still is.
#[derive(Default)]
struct Old {
    tables: HashMap<String, (TableAt, Arc<Block>)>,
    blocks: Vec<Arc<Block>>,
}

fn empty_para() -> Arc<Block> {
    Arc::new(Block::Para(Paragraph::new()))
}

impl Word {
    /// The room's document as the model: `base` is the file everyone began with, whose own things
    /// (what isn't in the room) stay.
    pub fn attach(sh: &Shared, base: &mut Document) -> Word {
        let mut w = Word::empty(sh);
        for b in base.media.values().chain(base.passthrough.values()) {
            w.blobs.insert(hash(b), b.clone());
        }
        w.colls_in(sh, base, None);
        let old = Old { tables: HashMap::new(), blocks: std::mem::take(&mut base.body) };
        let text = sh.doc.get_text("body");
        let units = w.units(sh, &rich::read(&text, None), old, None);
        w.body = Story { text, units };
        base.body = blocks(&w.body, true);
        w.parts_in(sh, base, None);
        w.count();
        w.shown = base.clone();
        w
    }

    /// Takes over what changed (an import, an undo): `d` then is the room's document. It has to be
    /// what `out` last saw, or (after the app's own undo, which this replaces) anything.
    pub fn take(&mut self, sh: &Shared, ch: &Changes, d: &mut Document) {
        let mut now = self.shown.clone();
        now.kept = std::mem::take(&mut d.kept);
        now.missing_pictures = std::mem::take(&mut d.missing_pictures);
        self.colls_in(sh, &mut now, Some(ch));
        let ch = &mut Hot::new(sh, ch);
        ch.objs.extend(self.twice.iter().cloned());
        ch.tables.extend(self.twice.iter().cloned());
        let mut body = std::mem::replace(&mut self.body, Story { text: sh.doc.get_text("body"), units: Vec::new() });
        if self.story_in(sh, &mut body, ch) {
            now.body = blocks(&body, true);
        }
        self.body = body;
        self.parts_in(sh, &mut now, Some(ch));
        // (a command that makes the document anew drops the pictures somebody else still shows)
        for (c, store) in [(Coll::Media, &mut now.media), (Coll::Kept, &mut now.passthrough)] {
            for (k, f) in self.colls.get(&c).into_iter().flatten() {
                if !store.contains_key(k) {
                    if let Some(b) = f.get("h").and_then(Value::as_str).and_then(|h| self.blobs.get(h)) {
                        store.insert(k.clone(), b.clone());
                    }
                }
            }
        }
        self.count();
        self.shown = now.clone();
        *d = now;
    }

    fn count(&mut self) {
        fn walk<'a>(s: &'a Story, seen: &mut HashSet<&'a str>, twice: &mut HashSet<String>) {
            for u in &s.units {
                for k in u.objs.iter().chain(u.table.as_ref().map(|t| &t.key)) {
                    if !seen.insert(k) {
                        twice.insert(k.clone());
                    }
                }
                u.table.iter().flat_map(|t| &t.rows).flat_map(|r| &r.cells).for_each(|c| walk(&c.story, seen, twice));
            }
        }
        let (mut seen, mut twice) = (HashSet::new(), HashSet::new());
        for s in std::iter::once(&self.body).chain(self.parts.values()) {
            walk(s, &mut seen, &mut twice);
        }
        self.twice = twice;
    }

    fn parts_in(&mut self, sh: &Shared, d: &mut Document, ch: Option<&Hot>) {
        let texts = sh.doc.get_map("partText");
        let ids = self.colls.get(&Coll::Parts).cloned().unwrap_or_default();
        let mut was = std::mem::take(&mut d.parts);
        let mut stories = std::mem::take(&mut self.parts);
        for (k, f) in ids {
            let Ok(i) = k.parse::<u32>() else { continue };
            let old = was.remove(&i).map(|p| p.blocks);
            let mut f = f;
            f.insert("blocks".into(), json!([]));
            let mut p: Part = some(f);
            let had = stories.remove(&i).filter(|_| ch.is_some_and(|c| !replaced(c.ch, &texts, &k)));
            let st = match (had, ch, &old) {
                (Some(mut st), Some(ch), _) => {
                    let new = self.story_in(sh, &mut st, ch);
                    p.blocks = match old {
                        Some(b) if !new => b,
                        _ => blocks(&st, false),
                    };
                    st
                }
                _ => {
                    let Some(text) = as_text(texts.get(&k)) else {
                        p.blocks = vec![empty_para()];
                        d.parts.insert(i, p);
                        continue;
                    };
                    let units = self.units(sh, &rich::read(&text, None), Old { tables: HashMap::new(), blocks: old.unwrap_or_default() }, None);
                    let st = Story { text, units };
                    p.blocks = blocks(&st, false);
                    st
                }
            };
            self.parts.insert(i, st);
            d.parts.insert(i, p);
        }
    }

    /// Reads the story's changed places again. False: nothing of it changed.
    fn story_in(&mut self, sh: &Shared, st: &mut Story, ch: &Hot) -> bool {
        let none = Vec::new();
        let delta = ch.ch.texts.get(&st.text.id()).unwrap_or(&none);
        if !ch.story(st) {
            return false;
        }
        let lens: Vec<usize> = st.units.iter().map(|u| u.chars).collect();
        let groups = moved(&lens, delta, |i| ch.unit(&st.units[i]), |i| !st.units[i].ended);
        // from the end, so the places of those before stay
        for (range, from, to) in groups.into_iter().rev() {
            let mut old = Old::default();
            for u in st.units.splice(range.clone(), []) {
                if let Some(t) = u.table {
                    old.tables.insert(t.key.clone(), (t, u.block.clone()));
                }
                old.blocks.push(u.block);
            }
            let text = if from < to { rich::read(&st.text, Some((from, to))) } else { Rich::default() };
            let units = self.units(sh, &text, old, Some(ch));
            st.units.splice(range.start..range.start, units);
        }
        true
    }

    /// The paragraphs and tables these characters are.
    fn units(&mut self, sh: &Shared, text: &Rich, mut old: Old, ch: Option<&Hot>) -> Vec<Unit> {
        let mut out: Vec<Unit> = Vec::new();
        let mut p = Paragraph::new();
        let mut objs = Vec::new();
        let mut chars = 0usize;
        let tables = sh.doc.get_map("tables");
        let root = sh.doc.get_map("objs");
        let end = |p: &mut Paragraph, objs: &mut Vec<String>, chars: &mut usize, ended: bool| Unit {
            block: Arc::new(Block::Para(std::mem::replace(p, Paragraph::new()))),
            chars: std::mem::take(chars) + usize::from(ended),
            ended,
            objs: std::mem::take(objs),
            table: None,
        };
        for (s, a) in &text.spans {
            let mut props: Option<CharProps> = None;
            for c in s.chars() {
                match c {
                    PARA => {
                        let (mut pp, mut ps) = (Fields::new(), Fields::new());
                        for (k, v) in a.iter() {
                            if let Some(k) = k.strip_prefix("p/") {
                                pp.insert(k.into(), v.clone());
                            } else if let Some(k) = k.strip_prefix("ps/").filter(|k| !k.is_empty()) {
                                ps.insert(k.into(), v.clone());
                            }
                        }
                        p.props = some(self.in_fields(pp));
                        p.mark = self.char_props(a, "pm/");
                        if a.contains_key("ps/") {
                            p.section = Some(Box::new(some(self.in_fields(ps))));
                        }
                        out.push(end(&mut p, &mut objs, &mut chars, true));
                    }
                    TABLE => {
                        if chars > 0 {
                            out.push(end(&mut p, &mut objs, &mut chars, false));
                        }
                        let key = a.get("t").and_then(Value::as_str).unwrap_or("").to_string();
                        let (table, block) = self.table_in(sh, &tables, &key, old.tables.remove(&key).filter(|_| !self.twice.contains(&key)), ch);
                        out.push(Unit { block, chars: 1, ended: true, objs: Vec::new(), table });
                    }
                    c => {
                        chars += 1;
                        let props = props.get_or_insert_with(|| self.char_props(a, "c/"));
                        p.text.push(c);
                        match p.runs.last_mut() {
                            Some(r) if r.props == *props => r.len += c.len_utf8(),
                            _ => p.runs.push(Run { len: c.len_utf8(), props: props.clone() }),
                        }
                        if c == OBJ {
                            let key = a.get("o").and_then(Value::as_str).unwrap_or("").to_string();
                            let f = as_map(root.get(&key)).map(|m| rows::read_fields(&m)).unwrap_or_default();
                            let o = lenient(self.in_fields(f.clone())).unwrap_or(InlineObject::Opaque { format: String::new(), xml: String::new(), text: String::new() });
                            self.objs.insert(key.clone(), f);
                            objs.push(key);
                            p.objects.push(o);
                        }
                    }
                }
            }
        }
        if chars > 0 {
            out.push(end(&mut p, &mut objs, &mut chars, false));
        }
        // what is as it was is what it was: its layout and the markup kept with it stay good
        let same = pair_by(old.blocks.len(), out.len(), |a, b| old.blocks[a] == out[b].block, |_, _| false);
        for (u, i) in out.iter_mut().zip(same) {
            if let Some(i) = i {
                u.block = old.blocks[i].clone();
            }
        }
        out
    }

    fn table_in(&mut self, sh: &Shared, tables: &LoroMap, key: &str, old: Option<(TableAt, Arc<Block>)>, ch: Option<&Hot>) -> (Option<TableAt>, Arc<Block>) {
        let nothing = || (None, Arc::new(Block::Table(Table::new(1, 1, 72.0))));
        let Some(map) = as_map(tables.get(key)) else { return nothing() };
        let Some(list) = as_list(map.get("rows")) else { return nothing() };
        let mut had: HashMap<ContainerID, (RowAt, Option<Row>)> = HashMap::new();
        if let Some((mut t, b)) = old.filter(|(t, _)| t.map.id() == map.id()) {
            if ch.is_some_and(|c| !c.table(&t)) {
                return (Some(t), b);
            }
            let was = b.as_table();
            for (i, r) in std::mem::take(&mut t.rows).into_iter().enumerate() {
                had.insert(r.map.id(), (r, was.and_then(|t| t.rows.get(i).cloned())));
            }
        }
        let props = props_in(&map);
        let mut t: Table = gather(self.in_fields(props.clone()), "rows");
        let mut rows_at = Vec::new();
        for i in 0..list.len() {
            let Some(rm) = as_map(list.get(i)) else { continue };
            let before = match had.remove(&rm.id()) {
                Some((at, Some(row))) if ch.is_some_and(|c| !c.row(&at)) => {
                    t.rows.push(row);
                    rows_at.push(at);
                    continue;
                }
                b => b,
            };
            let Some(cells) = as_list(rm.get("cells")) else { continue };
            let props = props_in(&rm);
            let mut row: Row = gather(self.in_fields(props.clone()), "cells");
            let mut had: HashMap<ContainerID, CellAt> = before.map(|b| b.0.cells.into_iter().map(|c| (c.map.id(), c)).collect()).unwrap_or_default();
            let mut cells_at = Vec::new();
            for j in 0..cells.len() {
                let Some(cm) = as_map(cells.get(j)) else { continue };
                let Some(text) = as_text(cm.get("text")) else { continue };
                let props = props_in(&cm);
                let mut c: Cell = gather(self.in_fields(props.clone()), "blocks");
                let story = match (had.remove(&cm.id()), ch) {
                    (Some(mut a), Some(ch)) => {
                        self.story_in(sh, &mut a.story, ch);
                        a.story
                    }
                    _ => {
                        let units = self.units(sh, &rich::read(&text, None), Old::default(), None);
                        Story { text, units }
                    }
                };
                c.blocks = blocks(&story, true);
                row.cells.push(c);
                cells_at.push(CellAt { map: cm, props, story });
            }
            if row.cells.is_empty() {
                // all its cells were taken out while somebody else kept the row
                row.cells.push(Cell::empty());
            }
            t.rows.push(row);
            rows_at.push(RowAt { map: rm, props, list: cells, cells: cells_at });
        }
        if t.rows.is_empty() {
            t.rows.push(Row { cells: vec![Cell::empty()], ..Default::default() });
        }
        (Some(TableAt { key: key.into(), map, props, list, rows: rows_at }), Arc::new(Block::Table(t)))
    }

    fn colls_in(&mut self, sh: &Shared, d: &mut Document, ch: Option<&Changes>) {
        for (c, name) in Coll::ALL {
            let m = sh.doc.get_map(name);
            // (one this client's document has no number for any more, after it was made anew)
            let lost = c == Coll::Revisions && self.colls.get(&c).is_some_and(|r| r.keys().any(|k| !self.rev_at.contains_key(k)));
            if ch.is_some_and(|ch| !ch.touches(&m)) && !lost {
                continue;
            }
            let rows = rows::read(&m);
            match c {
                Coll::One => {
                    let get = |k: &str| self.in_fields(rows.get(k).cloned().unwrap_or_default());
                    d.last_section = some(get("section"));
                    d.settings = some(get("settings"));
                    d.core = some(get("core"));
                    let mut f = get("sheet");
                    f.insert("styles".into(), json!([]));
                    let mut s: StyleSheet = lenient(f).unwrap_or_else(StyleSheet::empty);
                    s.styles = d.styles.styles.clone();
                    d.styles = Arc::new(s);
                    let n = get("notes");
                    let one = |k: &str| n.get(k).cloned().unwrap_or(Value::Null);
                    d.footnote_separators = serde_json::from_value(one("footnote")).unwrap_or_default();
                    d.endnote_separators = serde_json::from_value(one("endnote")).unwrap_or_default();
                    d.glossary = serde_json::from_value(one("glossary")).unwrap_or_default();
                    d.fit_state = serde_json::from_value(one("fit")).unwrap_or_default();
                }
                Coll::Styles => {
                    let r: Rows = rows.iter().map(|(k, f)| (k.clone(), self.in_fields(f.clone()))).collect();
                    Arc::make_mut(&mut d.styles).styles = in_order(&r);
                }
                Coll::Abstracts => Arc::make_mut(&mut d.numbering).abstracts = in_order(&rows),
                Coll::Nums => Arc::make_mut(&mut d.numbering).nums = in_order(&rows),
                Coll::Comments => d.comments = rows.iter().filter_map(|(k, f)| Some((k.parse().ok()?, lenient(f.clone())?))).collect(),
                Coll::Sources => d.sources = in_order(&rows),
                Coll::Props => d.custom_props = in_order(&rows),
                Coll::Parts => {}
                Coll::Revisions => {
                    for k in rows.keys() {
                        if !self.rev_at.contains_key(k) {
                            self.rev_at.insert(k.clone(), self.revs.len() as u32);
                            self.revs.push(k.clone());
                        }
                    }
                    d.revisions = self.revs.iter().map(|k| rows.get(k).and_then(record).unwrap_or_default()).collect();
                }
                Coll::Media | Coll::Kept => {
                    let store = if c == Coll::Media { &mut d.media } else { &mut d.passthrough };
                    for (k, f) in &rows {
                        let Some(h) = f.get("h").and_then(Value::as_str) else { continue };
                        match self.blobs.get(h) {
                            Some(b) => {
                                if store.get(k).is_none_or(|o| !Arc::ptr_eq(o, b)) {
                                    store.insert(k.clone(), b.clone());
                                }
                            }
                            None => {
                                self.wanted.insert(h.to_string());
                            }
                        }
                    }
                }
            }
            self.colls.insert(c, rows);
        }
    }

    /// A picture that came from the room. True: the document shows it.
    pub fn blob(&mut self, h: &str, bytes: Vec<u8>, d: &mut Document) -> bool {
        if hash(&bytes) != h {
            return false;
        }
        self.wanted.remove(h);
        let b = Arc::new(bytes);
        self.blobs.insert(h.into(), b.clone());
        let mut any = false;
        for c in [Coll::Media, Coll::Kept] {
            for (k, f) in self.colls.get(&c).into_iter().flatten() {
                if f.get("h").and_then(Value::as_str) == Some(h) {
                    for doc in [&mut *d, &mut self.shown] {
                        let store = if c == Coll::Media { &mut doc.media } else { &mut doc.passthrough };
                        store.insert(k.clone(), b.clone());
                    }
                    any = true;
                }
            }
        }
        any
    }
}

/// `end`: the body and a table's cell end with a paragraph (a header's file may not have it so).
fn blocks(st: &Story, end: bool) -> Blocks {
    let mut v: Blocks = st.units.iter().map(|u| u.block.clone()).collect();
    if v.last().is_none_or(|b| end && b.as_table().is_some()) {
        v.push(empty_para());
    }
    v
}

// ---- places ----------------------------------------------------------------------------------------

impl Word {
    /// The text and character a place of the document is at.
    pub fn locate(&self, p: &Pos) -> Option<(LoroText, usize)> {
        let mut st = match p.story {
            StoryRef::Body => &self.body,
            StoryRef::Part(i) => self.parts.get(&i)?,
        };
        let mut path = &p.path.0[..];
        while path.len() >= 4 {
            let t = st.units.get(path[0] as usize)?.table.as_ref()?;
            st = &t.rows.get(path[1] as usize)?.cells.get(path[2] as usize)?.story;
            path = &path[3..];
        }
        let b = *path.first()? as usize;
        let u = st.units.get(b)?;
        let at: usize = st.units[..b].iter().map(|u| u.chars).sum();
        let inside = u.block.as_para().and_then(|q| q.text.get(..p.off.min(q.text.len()))).map_or(0, |t| t.chars().count());
        Some((st.text.clone(), at + inside))
    }

    /// The document's place at a text's character.
    pub fn pos(&self, text: &ContainerID, at: usize) -> Option<Pos> {
        std::iter::once((StoryRef::Body, &self.body))
            .chain(self.parts.iter().map(|(i, s)| (StoryRef::Part(*i), s)))
            .find_map(|(story, st)| find(st, text, at).map(|(path, off)| Pos { story, path: Path(path), off }))
    }
}

fn find(st: &Story, text: &ContainerID, at: usize) -> Option<(Vec<u32>, usize)> {
    if st.text.id() == *text {
        let mut left = at;
        let last = st.units.len().saturating_sub(1);
        for (i, u) in st.units.iter().enumerate() {
            if left < u.chars + usize::from(!u.ended) || i == last {
                let off = u.block.as_para().map_or(0, |p| p.text.char_indices().nth(left).map_or(p.text.len(), |c| c.0));
                return Some((vec![i as u32], off));
            }
            left -= u.chars;
        }
        return Some((vec![0], 0));
    }
    for (b, u) in st.units.iter().enumerate() {
        for (r, row) in u.table.iter().flat_map(|t| t.rows.iter().enumerate()) {
            for (c, cell) in row.cells.iter().enumerate() {
                if let Some((path, off)) = find(&cell.story, text, at) {
                    return Some(([vec![b as u32, r as u32, c as u32], path].concat(), off));
                }
            }
        }
    }
    None
}

/// The document's content, to compare two people's: equal runs joined, revisions by who and when
/// (each client has its own order of them), pictures by their hash.
pub fn canonical(d: &Document) -> Value {
    fn norm(b: &mut Blocks) {
        for b in b {
            match Arc::make_mut(b) {
                Block::Para(p) => {
                    let mut runs: Vec<Run> = Vec::new();
                    for r in std::mem::take(&mut p.runs).into_iter().filter(|r| r.len > 0) {
                        match runs.last_mut() {
                            Some(l) if l.props == r.props => l.len += r.len,
                            _ => runs.push(r),
                        }
                    }
                    p.runs = runs;
                }
                Block::Table(t) => t.rows.iter_mut().flat_map(|r| &mut r.cells).for_each(|c| norm(&mut c.blocks)),
            }
        }
    }
    fn walk(v: &mut Value, revs: &[Value]) {
        match v {
            Value::Object(m) => {
                for (k, v) in m.iter_mut() {
                    match (k.as_str(), v.as_u64()) {
                        ("rev" | "ins" | "del", Some(i)) => *v = revs.get(i as usize).cloned().unwrap_or(Value::Null),
                        _ => walk(v, revs),
                    }
                }
            }
            Value::Array(a) => a.iter_mut().for_each(|v| walk(v, revs)),
            _ => {}
        }
    }
    let mut d = d.clone();
    norm(&mut d.body);
    d.parts.values_mut().for_each(|p| norm(&mut p.blocks));
    let store = |s: &mut Store| std::mem::take(s).iter().map(|(k, b)| (k.clone(), Value::from(hash(b)))).collect::<serde_json::Map<_, _>>();
    let (media, kept) = (store(&mut d.media), store(&mut d.passthrough));
    let revs: Vec<Value> = std::mem::take(&mut d.revisions).iter().map(|r| json!(r)).collect();
    let mut v = serde_json::to_value(&d).unwrap_or_default();
    walk(&mut v, &revs);
    // (one nothing shows may be there or not: who undid it still has it)
    let all = v.to_string();
    v["media"] = Value::Object(media.into_iter().filter(|(k, _)| all.contains(k.as_str())).collect());
    v["passthrough"] = Value::Object(kept);
    v
}
