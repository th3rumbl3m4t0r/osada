//! GridCraft's workbook as a Loro document. A workbook can have a million cells, so the room only
//! has what became different from its file: flat maps by name, with what they don't mention as the
//! file has it. A cell is named by its lines (axis.rs), so what one writes in it lands in it
//! whatever rows others put in; everything a sheet has besides cells is lists of records.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gridcraft_engine::core::{CellRef, RangeRef, Value as Val};
use gridcraft_engine::formula::adjust::{self, Edit};
use gridcraft_engine::formula::{parse, print};
use gridcraft_engine::model::{Cell, CellPicture, Formula, LineInfo, PyCode, Sheet, SheetUid, Style, StyleId, StyleTable, Workbook};
use osada_sync::loro::{ContainerID, LoroMap, LoroResult, ValueOrContainer};
use osada_sync::node::pair_by;
use osada_sync::rows::{fields, lenient, ordered, record, Fields, Rows, ORDER};
use osada_sync::shared::{Changes, Shared};
use osada_sync::value::{from_loro, to_loro};
use serde_json::{json, Value};

mod align;
mod app;
mod comments;
mod axis;
mod refs;
pub use align::align;
pub use app::{app_id, follow, frame, hosted, others, tick};
#[cfg(target_arch = "wasm32")]
pub use osada_host::web::ticker;

use axis::{Axis, Line};
use refs::{back_value, cell_at, cell_key, cell_lines, out_value, range_at, range_key, Axes, Names, Refs};

/// The model's shape in Loro: a client with another can't join.
pub const SHAPE: u32 = 1;

type Two = (Axis, Axis);
/// Where the workbook's own lists are.
const WB: &str = "wb";

pub fn hash(b: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

/// A sheet's lists: the ones with an order, by their own names in the model.
macro_rules! lists {
    ($($f:ident)*) => {
        const LISTS: &[&str] = &[$(stringify!($f)),*];
        fn list_same(a: &Sheet, b: &Sheet, n: &str) -> bool {
            match n { $(stringify!($f) => a.$f == b.$f,)* _ => true }
        }
        fn list_copy(from: &Sheet, to: &mut Sheet, n: &str) {
            match n { $(stringify!($f) => to.$f.clone_from(&from.$f),)* _ => {} }
        }
        fn list_drop(s: &mut Sheet) {
            $(s.$f = Vec::new();)*
        }
        fn list_rows(s: &Sheet, n: &str) -> Vec<Fields> {
            match n { $(stringify!($f) => s.$f.iter().map(fields).collect(),)* _ => Vec::new() }
        }
        /// Puts the records there and says which of them the model knows.
        fn list_put(s: &mut Sheet, n: &str, rows: Vec<Fields>) -> Vec<bool> {
            let mut is = Vec::with_capacity(rows.len());
            match n {
                $(stringify!($f) => {
                    s.$f = rows.into_iter().filter_map(|r| { let x = lenient(r); is.push(x.is_some()); x }).collect();
                })*
                _ => {}
            }
            is
        }
    };
}
lists!(cond_formats validations tables charts images shapes sparklines slicers controls pivots edit_ranges);

/// What a sheet has by cell.
const BY_CELL: &[&str] = &["comments", "hyperlinks", "cell_pictures"];
/// Each person's own view of a sheet.
const OWN: &[&str] = &["view_active", "view_top_left", "zoom", "view", "show_formulas"];
const NAMES: &str = "names";
const SHEETS: &str = "sheets";

fn own(from: &Sheet, to: &mut Sheet) {
    to.view_active = from.view_active;
    to.view_top_left = from.view_top_left;
    to.zoom = from.zoom;
    to.view = from.view;
    to.show_formulas = from.show_formulas;
}

/// A sheet without its cells and lists: its settings.
fn shell(s: &Sheet) -> Sheet {
    let mut t = s.clone();
    t.cells = Default::default();
    t.spill = Default::default();
    t.spill_ranges = Default::default();
    t.cell_pictures = Default::default();
    t.cols = Default::default();
    t.rows = Default::default();
    t.merges = Vec::new();
    t.comments = Default::default();
    t.hyperlinks = Default::default();
    t.preserved = None;
    list_drop(&mut t);
    own(&Sheet::new(""), &mut t);
    t
}
fn shell_fields(s: &Sheet) -> Fields {
    let mut f = fields(&shell(s));
    for k in ["cells", "cell_pictures", "cols", "rows", "merges"].iter().chain(LISTS).chain(BY_CELL).chain(OWN) {
        f.remove(*k);
    }
    f
}

fn wb_shell(w: &Workbook) -> Workbook {
    let mut w = Workbook { styles: StyleTable::default(), ..w.clone() };
    w.sheets = Vec::new();
    w.names = Vec::new();
    w.vba_project = None;
    w.preserved = None;
    w.set_active_sheet(0);
    w.edits = Default::default();
    w
}
fn wb_fields(w: &Workbook) -> Fields {
    let mut f = fields(&wb_shell(w));
    for k in ["sheets", "names", "styles", "active_sheet", "vba_project"] {
        f.remove(k);
    }
    f
}

/// A comment's replies are records of their own, so that two people answering at once both do.
fn split_comment(f: &mut Fields) {
    let dates: Vec<Value> = f.remove("dates").and_then(|v| v.as_array().cloned()).unwrap_or_default();
    let date = |i: usize| dates.get(i).cloned().unwrap_or_else(|| json!(""));
    if date(0) != json!("") {
        f.insert("date".into(), date(0));
    }
    let r: Vec<Value> = f.remove("replies").and_then(|v| v.as_array().cloned()).unwrap_or_default();
    f.insert("replies".into(), r.iter().enumerate().map(|(i, r)| json!([r[0], r[1], date(i + 1)])).collect());
}
fn replies(f: &Fields) -> Vec<(String, Value)> {
    f.iter().filter_map(|(k, v)| Some((k.strip_prefix("r:")?.to_string(), v.clone()))).collect()
}
fn join_comment(f: &mut Fields) {
    let r = replies(f);
    f.retain(|k, _| !k.starts_with("r:"));
    let mut dates = vec![f.remove("date").unwrap_or_else(|| json!(""))];
    dates.extend(r.iter().map(|r| r.1[2].clone()));
    f.insert("replies".into(), r.iter().map(|r| json!([r.1[0], r.1[1]])).collect());
    if dates.iter().any(|d| *d != json!("")) {
        f.insert("dates".into(), dates.into());
    }
}

/// The records of a list as the model has them, pictures by their hash; those by cell with it.
type Raw = (Option<CellRef>, Fields);

/// The workbook as the room has it.
pub struct Grid {
    /// The room's file as it was opened.
    base: Arc<Workbook>,
    base_names: Names,
    base_rows: HashMap<(String, String), Rc<Rows>>,
    /// What the app has, as this last had it.
    pub(crate) shown: Arc<Workbook>,
    /// The room's names of its sheets, in their order.
    pub keys: Vec<String>,
    uids: HashMap<String, SheetUid>,
    names: Names,
    pub(crate) axes: Axes,
    /// The last of the app's row and column edits the room has.
    log: u64,
    /// What stands where in a sheet's lists: the room's names of the records shown.
    elems: HashMap<(String, String), Vec<String>>,
    /// Styles and what the room calls them.
    style_names: RefCell<HashMap<Style, String>>,
    style_of: HashMap<String, Style>,
    new_styles: RefCell<BTreeMap<String, Style>>,
    pub uploads: Vec<(String, Arc<Vec<u8>>)>,
    /// Sheets with tables whose columns are named by their cells.
    fitted: HashSet<String>,
    pub wanted: HashSet<String>,
    blobs: HashMap<String, Arc<Vec<u8>>>,
    /// The base's pictures are among `blobs`.
    hashed: bool,
    pub others: osada_host::Who,
}

fn map(sh: &Shared, kind: &str, sheet: &str) -> LoroMap {
    sh.doc.get_map(format!("{kind}:{sheet}"))
}
fn value(v: ValueOrContainer) -> Option<Value> {
    match v {
        ValueOrContainer::Value(v) => Some(from_loro(&v)),
        _ => None,
    }
}
fn each(m: &LoroMap, mut f: impl FnMut(&str, Value)) {
    m.for_each(|k, v| {
        if let Some(v) = value(v) {
            f(k, v);
        }
    });
}
fn get(m: &LoroMap, k: &str) -> Option<Value> {
    m.get(k).and_then(value)
}
fn put(m: &LoroMap, k: &str, v: &Value) -> LoroResult<()> {
    m.insert(k, to_loro(v))
}

fn same_content(a: Option<&Cell>, b: Option<&Cell>) -> bool {
    fn full(c: &&Cell) -> bool {
        c.has_content()
    }
    match (a.filter(full), b.filter(full)) {
        (None, None) => true,
        (Some(a), Some(b)) => match (&a.formula, &b.formula, &a.py, &b.py) {
            (Some(x), Some(y), _, _) => Arc::ptr_eq(x, y) || (x.text == y.text && x.array == y.array && x.dynamic == y.dynamic),
            (None, None, Some(x), Some(y)) => x.code == y.code && x.object == y.object && (y.stale || y.output.is_none() || x.output == y.output),
            (None, None, None, None) => a.value == b.value,
            _ => false,
        },
        _ => false,
    }
}

fn line_fields(i: &LineInfo) -> Fields {
    let none = fields(&LineInfo::default());
    let mut f = fields(i);
    f.retain(|k, v| none.get(k) != Some(v));
    f
}

impl Grid {
    fn of(base: Arc<Workbook>) -> Grid {
        let mut names = Names::default();
        let mut uids = HashMap::new();
        let mut keys = Vec::new();
        for (i, s) in base.sheets.iter().enumerate() {
            names.add(&i.to_string(), &s.name);
            uids.insert(i.to_string(), s.uid);
            keys.push(i.to_string());
        }
        let mut g = Grid {
            shown: base.clone(),
            base_names: names.clone(),
            base_rows: HashMap::new(),
            axes: keys.iter().map(|k| (k.clone(), Two::default())).collect(),
            keys,
            uids,
            names,
            log: base.edits.last().map_or(0, |e| e.0),
            elems: HashMap::new(),
            style_names: RefCell::default(),
            style_of: HashMap::new(),
            new_styles: RefCell::default(),
            uploads: Vec::new(),
            wanted: HashSet::new(),
            fitted: HashSet::new(),
            blobs: HashMap::new(),
            hashed: false,
            others: Default::default(),
            base,
        };
        for i in 0..g.base.sheets.len() {
            let k = i.to_string();
            for l in LISTS.iter().chain(BY_CELL).chain(&["merges"]) {
                g.elems.insert((k.clone(), l.to_string()), g.base_names_of(i, l));
            }
        }
        g.elems.insert((WB.into(), NAMES.into()), (0..g.base.names.len()).map(|i| format!("b{i}")).collect());
        g
    }

    /// What the room calls the base's records of a list.
    fn base_names_of(&self, i: usize, list: &str) -> Vec<String> {
        let Some(s) = self.base.sheets.get(i) else { return Vec::new() };
        let none = Two::default();
        match list {
            "merges" => s.merges.iter().map(|r| range_key(*r, &none)).collect(),
            "comments" => s.comments.keys().map(|c| cell_key(*c, &none)).collect(),
            "hyperlinks" => s.hyperlinks.keys().map(|c| cell_key(*c, &none)).collect(),
            "cell_pictures" => s.cell_pictures.keys().map(|c| cell_key(*c, &none)).collect(),
            l => (0..list_rows(s, l).len()).map(|n| format!("b{n}")).collect(),
        }
    }

    fn refs(&self) -> Refs<'_> {
        Refs { names: &self.names, axes: &self.axes }
    }
    fn axes_of(&self, key: &str) -> Two {
        self.axes.get(key).cloned().unwrap_or_default()
    }
    fn base_sheet(&self, key: &str) -> Option<&Arc<Sheet>> {
        self.base.sheets.get(key.parse::<usize>().ok()?)
    }

    // ---- styles

    fn style_name(&self, t: &StyleTable, id: StyleId) -> String {
        let s = t.get(id);
        if (id.0 as usize) < self.base.styles.len() && self.base.styles.get(id) == s {
            return format!("b{}", id.0);
        }
        self.style_names.borrow_mut().entry(s.clone()).or_insert_with(|| {
            let v = to_loro(&serde_json::to_value(s).unwrap_or_default());
            hash(format!("{v:?}").as_bytes())[..20].to_string()
        }).clone()
    }
    /// Its name; the style itself goes into the room besides.
    fn style_out(&self, sh: &Shared, t: &StyleTable, id: StyleId) -> String {
        let n = self.style_name(t, id);
        if !n.starts_with('b') || n.len() == 20 {
            if sh.doc.get_map("styles").get(&n).is_none() {
                self.new_styles.borrow_mut().insert(n.clone(), t.get(id).clone());
            }
        }
        n
    }
    fn style_back(&mut self, sh: &Shared, t: &mut StyleTable, name: &str) -> StyleId {
        if name.len() < 20 {
            if let Some(n) = name.strip_prefix('b').and_then(|n| n.parse().ok()) {
                return StyleId(n);
            }
        }
        if !self.style_of.contains_key(name) {
            let s = get(&sh.doc.get_map("styles"), name).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
            self.style_of.insert(name.into(), s);
        }
        t.intern(self.style_of.get(name).cloned().unwrap_or_default())
    }

    /// What the room has of a cell, for the tests to tell.
    #[doc(hidden)]
    pub fn said_of(&self, sh: &Shared, key: &str, at: CellRef) -> String {
        let name = cell_key(at, &self.axes_of(key));
        format!("{key} {name}: {:?} {:?}, in the file {:?}", get(&map(sh, "c", key), &name), get(&map(sh, "f", key), &name), self.base_cell(key, &name, true).map(|c| (c.style, c.value)))
    }

    // ---- pictures

    fn picture(&mut self, b: &Arc<Vec<u8>>) -> String {
        if b.is_empty() {
            return String::new();
        }
        let at = Arc::as_ptr(b);
        if let Some((h, _)) = self.blobs.iter().find(|(_, x)| Arc::as_ptr(x) == at) {
            return h.clone();
        }
        let h = hash(b);
        self.blobs.entry(h.clone()).or_insert_with(|| b.clone());
        h
    }
    fn picture_back(&mut self, h: &str) -> Arc<Vec<u8>> {
        if h.is_empty() {
            return Arc::default();
        }
        if !self.blobs.contains_key(h) && !std::mem::replace(&mut self.hashed, true) {
            for s in self.base.clone().sheets.iter() {
                s.images.iter().for_each(|i| drop(self.picture(&i.data)));
                s.cell_pictures.values().for_each(|p| drop(self.picture(&Arc::new(p.data.clone()))));
            }
        }
        match self.blobs.get(h) {
            Some(b) => b.clone(),
            None => {
                self.wanted.insert(h.into());
                Arc::default()
            }
        }
    }

    // ---- lists of records

    /// A list's records as sheet `i` of `w` has them.
    fn raw(&mut self, w: &Workbook, keys: &[String], i: usize, list: &str) -> Vec<Raw> {
        if list == NAMES {
            return w
                .names
                .iter()
                .map(|n| {
                    let mut f = fields(n);
                    if let Some(s) = n.scope {
                        f.insert("scope".into(), json!(keys.get(s)));
                    }
                    (None, f)
                })
                .collect();
        }
        let Some(s) = w.sheets.get(i) else { return Vec::new() };
        match list {
            "comments" => s.comments.iter().map(|(c, v)| { let mut f = fields(v); split_comment(&mut f); (Some(*c), f) }).collect(),
            "hyperlinks" => s.hyperlinks.iter().map(|(c, v)| (Some(*c), fields(v))).collect(),
            "cell_pictures" => s
                .cell_pictures
                .iter()
                .map(|(c, p)| {
                    let h = self.picture(&Arc::new(p.data.clone()));
                    let mut f = fields(&CellPicture { data: Vec::new(), mime: p.mime.clone(), alt: p.alt.clone() });
                    f.insert("data".into(), json!(h));
                    (Some(*c), f)
                })
                .collect(),
            "images" => {
                let mut bare = Sheet::new("");
                bare.images = s.images.iter().map(|i| { let mut i = i.clone(); i.data = Arc::default(); i }).collect();
                let hashes: Vec<String> = s.images.iter().map(|i| self.picture(&i.data)).collect();
                list_rows(&bare, list).into_iter().zip(hashes).map(|(mut f, h)| { f.insert("data".into(), json!(h)); (None, f) }).collect()
            }
            _ => list_rows(s, list)
                .into_iter()
                .map(|mut f| {
                    // (what a PivotTable's report has where is worked out from it)
                    f.remove("data_index");
                    (None, f)
                })
                .collect(),
        }
    }

    /// The same with every reference in them as the room has it.
    fn encoded(&mut self, w: &Workbook, keys: &[String], i: usize, list: &str, refs: &Refs) -> Vec<Raw> {
        let mut m = bare(w, i, list);
        m.rewrite_references(&|h, e| refs.out(h.sheet.and_then(|i| keys.get(i)).map_or("", String::as_str), e));
        let axes = keys.get(i).and_then(|k| refs.axes.get(k)).cloned().unwrap_or_default();
        let mut rows = self.raw(&m, keys, i, list);
        for (_, f) in &mut rows {
            f.iter_mut().for_each(|(k, v)| out_value(v, k, &axes));
        }
        rows
    }

    fn base_list(&mut self, key: &str, list: &str) -> Rc<Rows> {
        let at = (key.to_string(), list.to_string());
        if let Some(r) = self.base_rows.get(&at) {
            return r.clone();
        }
        let mut out = Rows::new();
        let base = self.base.clone();
        let keys: Vec<String> = (0..base.sheets.len()).map(|i| i.to_string()).collect();
        if list == SHEETS {
            for (i, s) in base.sheets.iter().enumerate() {
                let mut f = shell_fields(s);
                f.iter_mut().for_each(|(k, v)| out_value(v, k, &Two::default()));
                f.insert(ORDER.into(), json!(i as f64 + 1.0));
                out.insert(i.to_string(), f);
            }
        } else if key == WB || self.base_sheet(key).is_some() {
            let (names, axes) = (self.base_names.clone(), Axes::new());
            let i = key.parse().unwrap_or(0);
            let ids = if key == WB { (0..base.names.len()).map(|i| format!("b{i}")).collect() } else { self.base_names_of(i, list) };
            let rows = self.encoded(&base, &keys, i, list, &Refs { names: &names, axes: &axes });
            for (n, ((_, mut f), id)) in rows.into_iter().zip(ids).enumerate() {
                if list == "comments" {
                    let r = f.remove("replies");
                    for (n, r) in r.iter().flat_map(|r| r.as_array()).flatten().enumerate() {
                        f.insert(format!("r:{n:06}"), r.clone());
                    }
                }
                f.insert(ORDER.into(), json!(n as f64 + 1.0));
                out.insert(id, f);
            }
        }
        let out = Rc::new(out);
        self.base_rows.insert(at, out.clone());
        out
    }

    fn list_map(sh: &Shared, key: &str, list: &str) -> LoroMap {
        sh.doc.get_map(if list == SHEETS { SHEETS.to_string() } else { format!("l:{key}:{list}") })
    }

    /// A list's records as the room has them.
    fn state(&mut self, sh: &Shared, key: &str, list: &str) -> Rows {
        let base = self.base_list(key, list);
        let m = Self::list_map(sh, key, list);
        if m.is_empty() {
            return (*base).clone();
        }
        let mut rows = (*base).clone();
        let mut there: HashMap<String, bool> = HashMap::new();
        each(&m, |k, v| {
            let Some((e, f)) = k.split_once('/') else { return };
            if f.is_empty() {
                there.insert(e.into(), v == json!(true));
                return;
            }
            let row = rows.entry(e.into()).or_default();
            if v.is_null() {
                row.remove(f);
            } else {
                row.insert(f.into(), v);
            }
        });
        rows.retain(|k, _| there.get(k).copied().unwrap_or_else(|| base.contains_key(k)));
        rows
    }

    /// What `new` has in a list and `old` (whose records are `self.elems`) had not, for the room.
    /// `was`/`now`: the sheet's place in either.
    #[allow(clippy::too_many_arguments)]
    fn list_out(&mut self, sh: &Shared, key: &str, list: &str, old: (&Workbook, &[String], usize), new: (&Workbook, &[String], usize)) -> LoroResult<bool> {
        let same = match list {
            NAMES => old.0.names == new.0.names && old.1 == new.1,
            _ => {
                let (Some(a), Some(b)) = (old.0.sheets.get(old.2), new.0.sheets.get(new.2)) else { return Ok(false) };
                match list {
                    "comments" => a.comments == b.comments,
                    "hyperlinks" => a.hyperlinks == b.hyperlinks,
                    "cell_pictures" => a.cell_pictures == b.cell_pictures,
                    _ => list_same(a, b, list),
                }
            }
        };
        if same {
            return Ok(false);
        }
        let was = self.raw(old.0, old.1, old.2, list);
        let now = self.raw(new.0, new.1, new.2, list);
        if was == now {
            return Ok(false);
        }
        let at = (key.to_string(), list.to_string());
        let ids = self.elems.get(&at).cloned().unwrap_or_default();
        let by_cell = BY_CELL.contains(&list);
        let from: Vec<Option<usize>> = if by_cell {
            let there: HashMap<CellRef, usize> = was.iter().enumerate().filter_map(|(i, r)| Some((r.0?, i))).collect();
            now.iter().map(|r| r.0.and_then(|c| there.get(&c).copied())).collect()
        } else {
            let known = |f: &Fields| match list {
                NAMES => Some(json!([f.get("name"), f.get("scope")])),
                _ => f.get("id").filter(|i| **i != json!(0)).cloned(),
            };
            let (a, b): (Vec<_>, Vec<_>) = (was.iter().map(|r| known(&r.1)).collect(), now.iter().map(|r| known(&r.1)).collect());
            let once = |v: &[Option<Value>]| v.iter().flatten().map(Value::to_string).collect::<HashSet<_>>().len() == v.len();
            if once(&a) && once(&b) {
                b.iter().map(|k| a.iter().position(|x| x == k)).collect()
            } else {
                pair_by(was.len(), now.len(), |i, j| was[i].1 == now[j].1, |_, _| true)
            }
        };
        let (names, axes) = (self.names.clone(), std::mem::take(&mut self.axes));
        let enc = self.encoded(new.0, new.1, new.2, list, &Refs { names: &names, axes: &axes });
        self.axes = axes;
        let state = self.state(sh, key, list);
        let m = Self::list_map(sh, key, list);
        let two = self.axes_of(key);
        let mut did = false;
        for (i, id) in ids.iter().enumerate().take(was.len()) {
            if !from.contains(&Some(i)) {
                put(&m, &format!("{id}/"), &json!(false))?;
                did = true;
            }
        }
        let mut items = Vec::with_capacity(now.len());
        for (j, (c, f)) in now.iter().enumerate() {
            let here = from[j].and_then(|i| ids.get(i).map(|id| (i, id.clone())));
            let id = match (&here, c) {
                (Some((_, id)), _) => id.clone(),
                (None, Some(c)) => cell_key(*c, &two),
                (None, None) => sh.id(),
            };
            let none = Fields::new();
            let (had, before) = match &here {
                Some((i, _)) => (&was[*i].1, state.get(&id).unwrap_or(&none)),
                None => (&none, &none),
            };
            if here.is_none() {
                // one by cell can be there with fields of an earlier one
                if let Some(old) = state.get(&id) {
                    for k in old.keys().filter(|k| !f.contains_key(*k) && *k != ORDER) {
                        put(&m, &format!("{id}/{k}"), &Value::Null)?;
                    }
                }
                put(&m, &format!("{id}/"), &json!(true))?;
                did = true;
            }
            for k in f.keys().chain(had.keys().filter(|k| !f.contains_key(*k))) {
                if had.get(k) == f.get(k) {
                    continue;
                }
                if list == "comments" && k == "replies" {
                    did |= replies_out(sh, &m, &id, before, f.get(k))?;
                    continue;
                }
                let v = enc[j].1.get(k).cloned().unwrap_or(Value::Null);
                if before.get(k).unwrap_or(&Value::Null) != &v || here.is_none() {
                    if k == "data" {
                        if let Some(b) = v.as_str().and_then(|h| self.blobs.get_key_value(h)) {
                            self.uploads.push((b.0.clone(), b.1.clone()));
                        }
                    }
                    put(&m, &format!("{id}/{k}"), &v)?;
                    did = true;
                }
            }
            items.push((id, Fields::new()));
        }
        let ids: Vec<String> = items.iter().map(|i| i.0.clone()).collect();
        if !by_cell {
            for (id, f) in ordered(&state, items) {
                if state.get(&id).and_then(|s| s.get(ORDER)) != f.get(ORDER) {
                    put(&m, &format!("{id}/{ORDER}"), &f[ORDER])?;
                    did = true;
                }
            }
        }
        self.elems.insert(at, ids);
        Ok(did)
    }

    /// A list as the room has it, into sheet `i` of `w`, its references still the room's
    /// (`rewrite_references` with `Refs::back` comes after).
    fn list_back(&mut self, sh: &Shared, key: &str, list: &str, w: &mut Workbook, keys: &[String], i: usize) {
        let state = self.state(sh, key, list);
        let two = self.axes_of(key);
        let mut rows: Vec<(f64, String, Fields)> =
            state.into_iter().map(|(k, f)| (f.get(ORDER).and_then(Value::as_f64).unwrap_or(0.0), k, f)).collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let mut ids = Vec::with_capacity(rows.len());
        let mut out: Vec<Raw> = Vec::with_capacity(rows.len());
        for (_, id, mut f) in rows {
            f.remove(ORDER);
            let mut there = true;
            for (k, v) in f.iter_mut() {
                if !back_value(v, k, &two) {
                    *v = Value::Null;
                    there &= k == "last_range";
                }
            }
            if !there {
                continue;
            }
            let c = if BY_CELL.contains(&list) {
                let Some(c) = cell_at(&id, &two) else { continue };
                Some(c)
            } else {
                None
            };
            if list == "comments" {
                join_comment(&mut f);
            }
            f.retain(|_, v| !v.is_null());
            ids.push(id);
            out.push((c, f));
        }
        let mut is = Vec::new();
        if list == NAMES {
            w.names.clear();
            for (_, mut f) in out {
                let n = match f.get("scope").and_then(Value::as_str).map(|s| keys.iter().position(|k| k == s)) {
                    Some(None) => None,
                    Some(Some(i)) => { f.insert("scope".into(), json!(i)); lenient(f) }
                    None => lenient(f),
                };
                is.push(n.is_some());
                w.names.extend(n);
            }
        } else if let Some(s) = w.sheets.get_mut(i).map(Arc::make_mut) {
            match list {
                "comments" => {
                    s.comments = by_cell(out, &mut is);
                }
                "hyperlinks" => {
                    s.hyperlinks = by_cell(out, &mut is);
                }
                "cell_pictures" => {
                    s.cell_pictures.clear();
                    for (c, mut f) in out {
                        let data = f.remove("data").and_then(|d| Some(self.picture_back(d.as_str()?))).unwrap_or_default();
                        f.insert("data".into(), json!(""));
                        let p = lenient::<CellPicture>(f);
                        is.push(p.is_some());
                        if let (Some(c), Some(mut p)) = (c, p) {
                            p.data = (*data).clone();
                            s.cell_pictures.insert(c, Arc::new(p));
                        }
                    }
                }
                "images" => {
                    let mut datas = Vec::new();
                    let rows = out
                        .into_iter()
                        .map(|(_, mut f)| {
                            datas.push(f.remove("data").and_then(|d| Some(self.picture_back(d.as_str()?))).unwrap_or_default());
                            f.insert("data".into(), json!(""));
                            f
                        })
                        .collect();
                    is = list_put(s, list, rows);
                    let good = datas.into_iter().zip(&is).filter(|x| *x.1).map(|x| x.0);
                    s.images.iter_mut().zip(good).for_each(|(i, d)| i.data = d);
                }
                _ => is = list_put(s, list, out.into_iter().map(|r| r.1).collect()),
            }
        }
        let mut is = is.into_iter();
        ids.retain(|_| is.next().unwrap_or(false));
        self.elems.insert((key.into(), list.into()), ids);
    }

    // ---- cells

    fn cell_out(&self, refs: &Refs, host: &str, two: &Two, c: Option<&Cell>) -> Value {
        let Some(c) = c.filter(|c| c.has_content()) else { return Value::Null };
        if let Some(p) = &c.py {
            let mut p = (**p).clone();
            p.stale = false;
            return json!({ "py": p, "v": c.value });
        }
        if let Some(f) = &c.formula {
            let mut o = match f.with_expr(|e| print(&refs.out(host, e.clone()))) {
                Some(t) => json!({ "f": t }),
                None => json!({ "t": f.text }),
            };
            if let Some(a) = f.array {
                o["a"] = json!(range_key(a, two));
            }
            if f.dynamic {
                o["d"] = json!(true);
            }
            return o;
        }
        match &c.value {
            Val::Number(n) if n.is_finite() => json!(n),
            Val::Text(t) => json!(&**t),
            Val::Bool(b) => json!(b),
            v => json!({ "v": v }),
        }
    }

    /// Content of the room's put into `c`.
    fn cell_back(&self, refs: &Refs, host: &str, two: &Two, v: &Value, c: &mut Cell) {
        c.clear_content();
        match v {
            Value::Number(n) => c.value = Val::Number(n.as_f64().unwrap_or(0.0)),
            Value::String(s) => c.value = Val::from(s.as_str()),
            Value::Bool(b) => c.value = Val::Bool(*b),
            Value::Object(o) => {
                let array = || o.get("a").and_then(Value::as_str).and_then(|a| range_at(a, two));
                let dynamic = o.contains_key("d");
                if let Some(t) = o.get("f").and_then(Value::as_str) {
                    let f = match parse(t) {
                        Ok(e) => Formula::from_expr(refs.back(host, e)),
                        Err(_) => Formula::new(t),
                    };
                    c.formula = Some(Arc::new(Formula { array: array(), dynamic, ..f }));
                } else if let Some(t) = o.get("t").and_then(Value::as_str) {
                    c.formula = Some(Arc::new(Formula { text: t.into(), expr: None, array: array(), dynamic }));
                } else {
                    c.value = o.get("v").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
                    c.py = o.get("py").and_then(|p| serde_json::from_value::<PyCode>(p.clone()).ok()).map(Arc::new);
                }
            }
            _ => {}
        }
    }

    /// The file's formula as it reads now.
    fn formula_now(&self, host: &str, f: &Arc<Formula>) -> Arc<Formula> {
        let was = Refs { names: &self.base_names, axes: &Axes::new() };
        let now = self.refs();
        let two = self.axes_of(host);
        let array = f.array.map(|a| range_at(&range_key(a, &Two::default()), &two));
        let e = f.with_expr(|e| Some(now.back(host, was.out(host, e.clone()))).filter(|n| n != e)).flatten();
        if e.is_none() && array.is_none_or(|a| a == f.array) {
            return f.clone();
        }
        let new = match e {
            Some(e) => Formula::from_expr(e),
            None => (**f).clone(),
        };
        Arc::new(Formula { array: array.flatten(), dynamic: f.dynamic, ..new })
    }

    fn base_cell(&self, key: &str, name: &str, plain: bool) -> Option<Cell> {
        let (r, c) = cell_lines(name)?;
        let mut cell = self.base_sheet(key)?.cell(CellRef::new(r.in_file()?, c.in_file()?))?.clone();
        if let Some(f) = cell.formula.as_mut().filter(|_| !plain) {
            *f = self.formula_now(key, f);
        }
        Some(cell)
    }

    fn cells_out(&mut self, sh: &Shared, key: &str, old: (&Workbook, &Sheet), new: (&Workbook, &Sheet)) -> LoroResult<bool> {
        let mut did = false;
        let two = self.axes_of(key);
        let (cells, looks) = (map(sh, "c", key), map(sh, "f", key));
        for at in old.1.cells.diff(&new.1.cells) {
            let (a, b) = (old.1.cell(at), new.1.cell(at));
            let look = |w: &Workbook, c: Option<&Cell>| w.styles.get(c.map(|c| c.style).unwrap_or_default()).clone();
            let content = !same_content(a, b);
            let style = (a.map(|c| c.style) != b.map(|c| c.style)) && look(old.0, a) != look(new.0, b);
            if !content && !style {
                continue;
            }
            did = true;
            let name = cell_key(at, &two);
            let nothing = b.is_none() && self.base_cell(key, &name, true).is_none();
            if content {
                match self.cell_out(&self.refs(), key, &two, b) {
                    Value::Null if nothing => cells.delete(&name)?,
                    v => put(&cells, &name, &v)?,
                }
            }
            if style {
                match b {
                    None if nothing => looks.delete(&name)?,
                    None => put(&looks, &name, &json!("b0"))?,
                    Some(c) => put(&looks, &name, &json!(self.style_out(sh, &new.0.styles, c.style)))?,
                }
            }
        }
        Ok(did)
    }

    fn lines_out(&mut self, sh: &Shared, key: &str, old: (&Workbook, &Sheet), new: (&Workbook, &Sheet)) -> LoroResult<bool> {
        let mut did = false;
        let two = self.axes_of(key);
        for (kind, axis, a, b) in [("R", &two.0, &old.1.rows, &new.1.rows), ("C", &two.1, &old.1.cols, &new.1.cols)] {
            if a == b {
                continue;
            }
            let m = map(sh, kind, key);
            for i in a.keys().chain(b.keys().filter(|i| !a.contains_key(*i))) {
                let (x, y) = (a.get(i), b.get(i));
                let look = |w: &Workbook, l: Option<&LineInfo>| l.map(|l| (LineInfo { style: None, ..*l }, l.style.map(|s| w.styles.get(s).clone())));
                if look(old.0, x) == look(new.0, y) {
                    continue;
                }
                let v = match y {
                    None => Value::Null,
                    Some(l) => {
                        let mut f = line_fields(l);
                        if let Some(s) = l.style {
                            f.insert("style".into(), json!(self.style_out(sh, &new.0.styles, s)));
                        }
                        json!(f)
                    }
                };
                put(&m, &axis.line(*i).to_string(), &v)?;
                did = true;
            }
        }
        Ok(did)
    }

    fn lines_back(&mut self, sh: &Shared, key: &str, rows: bool, styles: &mut StyleTable) -> BTreeMap<u32, LineInfo> {
        let two = self.axes_of(key);
        let axis = if rows { &two.0 } else { &two.1 };
        let mut out = BTreeMap::new();
        if let Some(s) = self.base_sheet(key) {
            let from = if rows { &s.rows } else { &s.cols };
            if axis.plain() {
                out.clone_from(from);
            } else {
                out.extend(from.iter().filter_map(|(i, l)| Some((axis.index(&Line::file(*i)).ok()?, *l))));
            }
        }
        let mut all = Vec::new();
        each(&map(sh, if rows { "R" } else { "C" }, key), |k, v| all.push((k.to_string(), v)));
        for (k, v) in all {
            let Some(i) = Line::parse(&k).and_then(|l| axis.index(&l).ok()) else { continue };
            match v {
                Value::Object(m) => {
                    let mut f = fields(&LineInfo::default());
                    let style = m.get("style").and_then(Value::as_str).map(str::to_string);
                    f.extend(m.into_iter().filter(|(k, _)| k != "style"));
                    if let Some(mut l) = record::<LineInfo>(&f) {
                        l.style = style.map(|s| self.style_back(sh, styles, &s));
                        out.insert(i, l);
                    }
                }
                _ => {
                    out.remove(&i);
                }
            }
        }
        let max = if rows { gridcraft_engine::core::MAX_ROWS } else { gridcraft_engine::core::MAX_COLS };
        out.split_off(&max);
        out
    }

    // ---- merged cells: a set of ranges

    fn merges_back(&mut self, sh: &Shared, key: &str, s: &Sheet) -> Vec<RangeRef> {
        let two = self.axes_of(key);
        let mut ids: Vec<String> = self.base_sheet(key).map(|_| self.base_names_of(key.parse().unwrap_or(0), "merges")).unwrap_or_default();
        let mut more = Vec::new();
        let mut gone = HashSet::new();
        each(&map(sh, "m", key), |k, v| if v == json!(true) { more.push(k.to_string()) } else { gone.insert(k.to_string()); });
        let base: HashSet<&String> = ids.iter().collect();
        more.retain(|k| !base.contains(k));
        more.sort_unstable();
        ids.retain(|k| !gone.contains(k));
        let file = ids.len();
        ids.extend(more);
        let mut out: Vec<RangeRef> = Vec::with_capacity(ids.len());
        let mut shown = Vec::with_capacity(ids.len());
        for (n, id) in ids.into_iter().enumerate() {
            let Some(r) = range_at(&id, &two).filter(|r| !r.is_single()) else { continue };
            // two people's can overlap, and one can be in what the other made a table
            if (n >= file && out.iter().any(|o| o.intersects(&r))) || s.tables.iter().any(|t| t.range.intersects(&r)) && n >= file {
                continue;
            }
            out.push(r);
            shown.push(id);
        }
        self.elems.insert((key.into(), "merges".into()), shown);
        out
    }

    fn merges_out(&mut self, sh: &Shared, key: &str, old: &Sheet, new: &Sheet) -> LoroResult<bool> {
        if old.merges == new.merges {
            return Ok(false);
        }
        let two = self.axes_of(key);
        let at = (key.to_string(), "merges".to_string());
        let m = map(sh, "m", key);
        let ids: HashMap<RangeRef, String> = old.merges.iter().copied().zip(self.elems.get(&at).cloned().unwrap_or_default()).collect();
        let now: HashSet<RangeRef> = new.merges.iter().copied().collect();
        let mut did = false;
        for (_, id) in ids.iter().filter(|(r, _)| !now.contains(r)) {
            put(&m, id, &json!(false))?;
            did = true;
        }
        let mut shown = Vec::new();
        for r in &new.merges {
            shown.push(match ids.get(r) {
                Some(id) => id.clone(),
                None => {
                    let id = range_key(*r, &two);
                    put(&m, &id, &json!(true))?;
                    did = true;
                    id
                }
            });
        }
        self.elems.insert(at, shown);
        Ok(did)
    }

    // ---- the whole of it

    fn read_axes(&mut self, sh: &Shared, keys: &[String]) {
        self.axes = keys
            .iter()
            .map(|k| {
                let read = |kind: &str| {
                    let mut e = Vec::new();
                    each(&map(sh, kind, k), |k, _| e.push(k.to_string()));
                    Axis::read(e.iter().map(String::as_str))
                };
                (k.clone(), (read("r"), read("k")))
            })
            .collect();
    }

    /// The workbook as the room has it, nothing in it calculated. `styles`: the ones there are.
    fn render(&mut self, sh: &Shared, styles: &StyleTable) -> Workbook {
        let mut rows: Vec<(f64, String, Fields)> =
            self.state(sh, WB, SHEETS).into_iter().map(|(k, f)| (f.get(ORDER).and_then(Value::as_f64).unwrap_or(0.0), k, f)).collect();
        if rows.is_empty() {
            // each took out what the other left: a workbook has a sheet
            rows.extend(self.base_list(WB, SHEETS).iter().next().map(|(k, f)| (0.0, k.clone(), f.clone())));
        }
        rows.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let keys: Vec<String> = rows.iter().map(|r| r.1.clone()).collect();
        self.read_axes(sh, &keys);
        self.names = Names::default();
        let mut used = HashSet::new();
        for (_, k, f) in &mut rows {
            let name = f.get("name").and_then(Value::as_str).unwrap_or("Sheet").to_string();
            let mut own = name.clone();
            let mut n = 2;
            while !used.insert(own.to_lowercase()) {
                let tail = format!(" ({n})");
                own = name.chars().take(31 - tail.len()).chain(tail.chars()).collect();
                n += 1;
            }
            self.names.add(k, &own);
            f.insert("name".into(), json!(own));
        }
        let plain = self.refs().plain(&self.base_names);

        let mut wb = self.wb_back(sh, &(*self.base).clone());
        wb.styles = styles.clone();
        wb.sheets = Vec::with_capacity(rows.len());
        let mut back = !plain;
        let mut stores = Vec::with_capacity(rows.len());
        for (i, (_, k, f)) in rows.into_iter().enumerate() {
            let file = self.base_sheet(&k).cloned();
            let mut s = self.sheet_back(&k, f, file.as_deref());
            if let Some(b) = &file {
                s.preserved.clone_from(&b.preserved);
                s.file_id = b.file_id;
                own(b, &mut s);
            }
            s.uid = *self.uids.entry(k.clone()).or_default();
            stores.push(self.cells_back(sh, &k, &mut wb.styles, plain));
            s.rows = self.lines_back(sh, &k, true, &mut wb.styles);
            s.cols = self.lines_back(sh, &k, false, &mut wb.styles);
            wb.sheets.push(Arc::new(s));
            for l in LISTS.iter().chain(BY_CELL) {
                match &file {
                    Some(b) if plain && Self::list_map(sh, &k, l).is_empty() => {
                        let names = self.base_names_of(i_of(&k), l);
                        self.elems.insert((k.clone(), l.to_string()), names);
                        if let Some(s) = wb.sheets.get_mut(i).map(Arc::make_mut) {
                            match *l {
                                "comments" => s.comments.clone_from(&b.comments),
                                "hyperlinks" => s.hyperlinks.clone_from(&b.hyperlinks),
                                "cell_pictures" => s.cell_pictures.clone_from(&b.cell_pictures),
                                l => list_copy(b, s, l),
                            }
                        }
                    }
                    _ => {
                        back = true;
                        self.list_back(sh, &k, l, &mut wb, &keys, i);
                    }
                }
            }
        }
        if plain && Self::list_map(sh, WB, NAMES).is_empty() {
            wb.names.clone_from(&self.base.names);
            self.elems.insert((WB.into(), NAMES.into()), (0..self.base.names.len()).map(|i| format!("b{i}")).collect());
        } else {
            back = true;
            self.list_back(sh, WB, NAMES, &mut wb, &keys, 0);
        }
        if back {
            self.back_all(&mut wb, &keys);
        }
        for (s, cells) in wb.sheets.iter_mut().zip(stores) {
            Arc::make_mut(s).cells = cells;
        }
        self.fit(&mut wb, &keys);
        for (s, k) in wb.sheets.iter_mut().zip(&keys) {
            let s = Arc::make_mut(s);
            s.merges = self.merges_back(sh, k, s);
        }
        if wb.sheets.iter().all(|s| s.visibility != Default::default()) {
            if let Some(s) = wb.sheets.first_mut() {
                Arc::make_mut(s).visibility = Default::default();
            }
        }
        wb.refresh_equations();
        self.keys = keys;
        wb
    }

    fn fit(&mut self, wb: &mut Workbook, keys: &[String]) {
        let (fitted, out) = fit_tables(wb);
        for i in 0..wb.sheets.len() {
            if fitted.contains(&i) { self.fitted.insert(keys[i].clone()) } else { self.fitted.remove(&keys[i]) };
        }
        for (i, n) in out {
            if let Some(e) = self.elems.get_mut(&(keys[i].clone(), "tables".to_string())).filter(|e| n < e.len()) {
                e.remove(n);
            }
        }
    }

    fn back_all(&self, wb: &mut Workbook, keys: &[String]) {
        let refs = self.refs();
        wb.rewrite_references(&|h, e| refs.back(h.sheet.and_then(|i| keys.get(i)).map_or("", String::as_str), e));
    }

    /// A sheet's settings.
    fn sheet_back(&self, key: &str, mut f: Fields, file: Option<&Sheet>) -> Sheet {
        let two = self.axes_of(key);
        f.remove(ORDER);
        for (k, v) in f.iter_mut() {
            if !back_value(v, k, &two) {
                *v = Value::Null;
            }
        }
        let mut all = fields(&Sheet::new(""));
        all.extend(f);
        all.retain(|_, v| !v.is_null());
        lenient::<Sheet>(all).unwrap_or_else(|| {
            let mut s = file.map(shell).unwrap_or_else(|| Sheet::new(""));
            if let Some(n) = self.names.name.get(key) {
                s.name.clone_from(n);
            }
            s
        })
    }

    /// The workbook's own settings, the rest as `w` has it.
    fn wb_back(&self, sh: &Shared, w: &Workbook) -> Workbook {
        let m = sh.doc.get_map(WB);
        let mut f = fields(&wb_shell(&self.base));
        let mut vba = true;
        each(&m, |k, v| {
            if k == "vba_project" {
                vba = false;
            } else if v.is_null() {
                f.remove(k);
            } else {
                f.insert(k.into(), v);
            }
        });
        let Some(mut n) = lenient::<Workbook>(f) else { return w.clone() };
        let read = std::mem::take(&mut n.macros_read);
        n.macros = read.into_iter().filter_map(|m| serde_json::from_value(m).ok()).collect();
        n.sheets.clone_from(&w.sheets);
        n.names.clone_from(&w.names);
        n.styles.clone_from(&w.styles);
        n.vba_project = self.base.vba_project.clone().filter(|_| vba);
        n.preserved.clone_from(&w.preserved);
        n.macros_unread.clone_from(&w.macros_unread);
        n.source_dir.clone_from(&w.source_dir);
        n.source_path.clone_from(&w.source_path);
        n.region = w.region;
        n.set_active_sheet(w.active_sheet());
        n
    }

    fn cells_back(&mut self, sh: &Shared, key: &str, styles: &mut StyleTable, plain: bool) -> gridcraft_engine::model::CellStore {
        let two = self.axes_of(key);
        let mut out = gridcraft_engine::model::CellStore::new();
        if let Some(s) = self.base_sheet(key) {
            let still = two.0.plain() && two.1.plain();
            if still {
                out = s.cells.clone();
            }
            if !still || !plain {
                for (c, cell) in s.cells.iter() {
                    if still && cell.formula.is_none() {
                        continue;
                    }
                    let (Ok(row), Ok(col)) = (two.0.index(&Line::file(c.row)), two.1.index(&Line::file(c.col))) else { continue };
                    let at = CellRef::new(row, col);
                    if !at.is_valid() {
                        continue;
                    }
                    let mut cell = cell.clone();
                    if let Some(f) = cell.formula.as_mut().filter(|_| !plain) {
                        let n = self.formula_now(key, f);
                        if still && Arc::ptr_eq(&n, f) {
                            continue;
                        }
                        *f = n;
                    }
                    out.set(at, cell);
                }
            }
        }
        let mut cells: Vec<(String, Value)> = Vec::new();
        each(&map(sh, "c", key), |k, v| cells.push((k.into(), v)));
        for (k, v) in cells {
            let Some(at) = cell_at(&k, &two) else { continue };
            let mut c = out.get(at).cloned().unwrap_or_default();
            self.cell_back(&self.refs(), key, &two, &v, &mut c);
            out.set(at, c);
        }
        let mut looks: Vec<(String, Value)> = Vec::new();
        each(&map(sh, "f", key), |k, v| looks.push((k.into(), v)));
        for (k, v) in looks {
            let (Some(at), Some(n)) = (cell_at(&k, &two), v.as_str()) else { continue };
            let mut c = out.get(at).cloned().unwrap_or_default();
            c.style = self.style_back(sh, styles, n);
            out.set(at, c);
        }
        out
    }

    // ---- what the app's side does

    pub fn seed(sh: &Shared, wb: &Arc<Workbook>) -> LoroResult<Grid> {
        // (the file is all there is; a room has a beginning all the same)
        put(&sh.doc.get_map("room"), "shape", &json!(SHAPE))?;
        sh.commit_seed();
        Ok(Grid::of(wb.clone()))
    }

    pub fn attach(sh: &Shared, wb: &Arc<Workbook>) -> Grid {
        let mut g = Grid::of(wb.clone());
        let styles = wb.styles.clone();
        let new = g.render(sh, &styles);
        g.shown = Arc::new(new);
        g
    }

    /// The room's names for a workbook's sheets: by which sheet it is, else (another file) by name
    /// and place.
    fn keys_for(&self, sh: &Shared, new: &Workbook) -> Vec<String> {
        let by: HashMap<u64, &String> = self.keys.iter().filter_map(|k| Some((self.uids.get(k)?.get(), k))).collect();
        let mut out: Vec<Option<String>> = new.sheets.iter().map(|s| by.get(&s.uid.get()).map(|k| k.to_string())).collect();
        let mut left: Vec<&String> = self.keys.iter().filter(|k| !out.iter().flatten().any(|o| o == *k)).collect();
        for (o, s) in out.iter_mut().zip(&new.sheets).filter(|x| x.0.is_none()) {
            if let Some(i) = left.iter().position(|k| self.names.key.get(&s.name.to_lowercase()) == Some(*k)) {
                *o = Some(left.remove(i).clone());
            }
        }
        let other = out.iter().all(Option::is_none) && out.len() == left.len();
        out.into_iter().enumerate().map(|(i, o)| o.unwrap_or_else(|| if other { left[i].clone() } else { sh.id() })).collect()
    }

    /// What the app's workbook has that the room has not.
    pub fn out(&mut self, sh: &Shared, app: &Arc<Workbook>) -> LoroResult<bool> {
        if Arc::ptr_eq(app, &self.shown) {
            return Ok(false);
        }
        let old = self.shown.clone();
        let new = &by_table(&old.styles, app);
        let mut did = false;
        let keys = self.keys_for(sh, new);
        // rows and columns put in and taken out since, as they were done
        let mut moved = false;
        let log = self.log;
        for (n, name, e) in new.edits.iter().filter(|e| e.0 > log) {
            self.log = *n;
            let by = |w: &Workbook, keys: &[String]| w.sheet_index(name).and_then(|i| keys.get(i).cloned());
            let Some(k) = by(new, &keys).or_else(|| by(&old, &self.keys)).filter(|k| self.keys.contains(k)) else { continue };
            let (axis, at, count, insert) = match e {
                Edit::Insert { axis, at, count } => (*axis, *at, *count, true),
                Edit::Delete { axis, at, count } => (*axis, *at, *count, false),
                // the others move cells, not lines: what they did shows in the cells
                _ => continue,
            };
            let two = self.axes.entry(k.clone()).or_default();
            let (a, kind) = if axis == adjust::Axis::Rows { (&mut two.0, "r") } else { (&mut two.1, "k") };
            let id = sh.id();
            let e = if insert { a.insert(at, count, &id) } else { a.delete(at, count, &id) };
            let m = map(sh, kind, &k);
            for x in &e.put {
                put(&m, x, &json!(true))?;
            }
            for x in &e.out {
                m.delete(x)?;
            }
            moved = true;
        }
        // which sheets there are, their order and names
        let sheets = sh.doc.get_map(SHEETS);
        let state = self.state(sh, WB, SHEETS);
        let mut others = false;
        // two of one name are told apart by their place: where these change, each keeps the name it has
        let mut names = keys != self.keys || keys.iter().zip(&new.sheets).any(|(k, s)| self.names.name.get(k) != Some(&s.name));
        for k in self.keys.iter().filter(|k| !keys.contains(k)) {
            put(&sheets, &format!("{k}/"), &json!(false))?;
            others = true;
        }
        let items = keys.iter().map(|k| (k.clone(), Fields::new())).collect();
        for (k, f) in ordered(&state, items) {
            if state.get(&k).and_then(|s| s.get(ORDER)) != f.get(ORDER) {
                put(&sheets, &format!("{k}/{ORDER}"), &f[ORDER])?;
                (did, names) = (true, true);
            }
        }
        for (k, s) in keys.iter().zip(&new.sheets) {
            let there = self.keys.contains(k);
            if !there {
                put(&sheets, &format!("{k}/"), &json!(true))?;
                self.uids.insert(k.clone(), s.uid);
                others = true;
            }
            let said = || state.get(k).and_then(|f| f.get("name")).and_then(Value::as_str) != Some(&s.name);
            if !there || names && said() {
                put(&sheets, &format!("{k}/name"), &json!(s.name))?;
                others = true;
            }
        }
        did |= moved || others;
        // as the room has it with that: what the app has besides is what the person did
        let before = if moved || others { Arc::new(self.render(sh, &old.styles)) } else { old };
        let was = self.keys.clone();
        for (i, (k, s)) in keys.iter().zip(&new.sheets).enumerate() {
            let Some(j) = was.iter().position(|w| w == k) else { continue };
            let b = &before.sheets[j];
            if Arc::ptr_eq(b, s) {
                continue;
            }
            did |= self.cells_out(sh, k, (&before, b), (new, s))?;
            did |= self.lines_out(sh, k, (&before, b), (new, s))?;
            for l in LISTS.iter().chain(BY_CELL) {
                did |= self.list_out(sh, k, l, (&before, &was, j), (new, &keys, i))?;
            }
            did |= self.merges_out(sh, k, b, s)?;
            if shell(b) != shell(s) {
                let two = self.axes_of(k);
                let (a, n) = (shell_fields(b), shell_fields(s));
                for f in n.keys().chain(a.keys().filter(|x| !n.contains_key(*x))) {
                    if a.get(f) == n.get(f) || f == "name" {
                        continue;
                    }
                    let mut v = n.get(f).cloned().unwrap_or(Value::Null);
                    out_value(&mut v, f, &two);
                    put(&sheets, &format!("{k}/{f}"), &v)?;
                    did = true;
                }
            }
        }
        did |= self.list_out(sh, WB, NAMES, (&before, &was, 0), (new, &keys, 0))?;
        if wb_shell(&before) != wb_shell(new) {
            let m = sh.doc.get_map(WB);
            let (a, n) = (wb_fields(&before), wb_fields(new));
            for f in n.keys().chain(a.keys().filter(|x| !n.contains_key(*x))).filter(|f| a.get(*f) != n.get(*f)) {
                put(&m, f, n.get(f).unwrap_or(&Value::Null))?;
                did = true;
            }
        }
        if before.vba_project.is_some() && new.vba_project.is_none() {
            put(&sh.doc.get_map(WB), "vba_project", &Value::Null)?;
            did = true;
        }
        self.keys = keys;
        self.shown = app.clone();
        Ok(did)
    }

    /// The styles used that the room does not have yet: of no step, or the undo of the one that
    /// was first to use a style would take it from everybody who uses it since.
    pub fn besides(&self, sh: &Shared) -> LoroResult<bool> {
        let new = std::mem::take(&mut *self.new_styles.borrow_mut());
        let m = sh.doc.get_map("styles");
        for (n, s) in &new {
            put(&m, n, &serde_json::to_value(s).unwrap_or_default())?;
        }
        Ok(!new.is_empty())
    }

    /// Whether `w` has nothing the room has not (each person's own view aside).
    pub fn is(&self, w: &Arc<Workbook>) -> bool {
        let s = &self.shown;
        if Arc::ptr_eq(w, s) {
            return true;
        }
        let w = &by_table(&s.styles, w);
        if w.sheets.len() != s.sheets.len() || w.names != s.names || (wb_shell(w) != wb_shell(s) && wb_fields(w) != wb_fields(s)) {
            return false;
        }
        w.sheets.iter().zip(&s.sheets).all(|(a, b)| {
            Arc::ptr_eq(a, b)
                || (a.uid.get() == b.uid.get()
                    && (shell(a) == shell(b) || shell_fields(a) == shell_fields(b))
                    && a.rows == b.rows
                    && a.cols == b.cols
                    && a.merges == b.merges
                    && a.comments == b.comments
                    && a.hyperlinks == b.hyperlinks
                    && a.cell_pictures == b.cell_pictures
                    && LISTS.iter().all(|l| list_same(a, b, l))
                    && a.cells.diff(&b.cells).iter().all(|c| {
                        let (x, y) = (a.cell(*c), b.cell(*c));
                        same_content(x, y) && w.styles.get(x.map(|c| c.style).unwrap_or_default()) == s.styles.get(y.map(|c| c.style).unwrap_or_default())
                    }))
        })
    }

    /// The room's changes put into the workbook shown. What has to be calculated: nothing, these
    /// cells, or all.
    pub fn take(&mut self, sh: &Shared, ch: &Changes) -> (Workbook, Recalc) {
        let mut cells: BTreeMap<String, BTreeMap<String, bool>> = BTreeMap::new();
        let mut lines: HashSet<(String, bool)> = HashSet::new();
        let mut lists: Vec<(String, String)> = Vec::new();
        let mut merges: Vec<String> = Vec::new();
        let mut shells: HashSet<String> = HashSet::new();
        let (mut all, mut book) = (false, false);
        for (c, keys) in &ch.maps {
            let ContainerID::Root { name, .. } = c else { continue };
            let name = name.to_string();
            match name.split_once(':') {
                Some(("c", s)) => cells.entry(s.into()).or_default().extend(keys.iter().map(|k| (k.clone(), true))),
                Some(("f", s)) => {
                    let m = cells.entry(s.into()).or_default();
                    keys.iter().for_each(|k| { m.entry(k.clone()).or_insert(false); });
                }
                Some(("r" | "k", _)) => all = true,
                Some((x @ ("R" | "C"), s)) => {
                    lines.insert((s.into(), x == "R"));
                }
                Some(("m", s)) => merges.push(s.into()),
                Some(("l", l)) => lists.extend(l.split_once(':').map(|(s, l)| (s.to_string(), l.to_string()))),
                None if name == SHEETS => {
                    for k in keys {
                        match k.split_once('/') {
                            Some((_, "" | "name" | ORDER)) => all = true,
                            Some((s, _)) => { shells.insert(s.into()); }
                            None => {}
                        }
                    }
                }
                None if name == WB => book = true,
                _ => {}
            }
        }
        if all {
            let styles = self.shown.styles.clone();
            let mut w = self.render(sh, &styles);
            w.edits = Default::default();
            return (w, Recalc::All);
        }
        let mut wb = if book { self.wb_back(sh, &self.shown.clone()) } else { (*self.shown).clone() };
        let plain = self.refs().plain(&self.base_names);
        let keys = self.keys.clone();
        let place = |k: &str| keys.iter().position(|x| x == k);
        let mut changed = Vec::new();
        for (k, names) in cells {
            let Some(i) = place(&k) else { continue };
            let two = self.axes_of(&k);
            let (cm, fm) = (map(sh, "c", &k), map(sh, "f", &k));
            for (name, content) in names {
                let Some(at) = cell_at(&name, &two) else { continue };
                let mut c = if content {
                    let mut c = self.base_cell(&k, &name, plain).unwrap_or_default();
                    if let Some(v) = get(&cm, &name) {
                        self.cell_back(&self.refs(), &k, &two, &v, &mut c);
                    }
                    changed.push((i, at));
                    c
                } else {
                    wb.sheets[i].cell(at).cloned().unwrap_or_default()
                };
                c.style = match get(&fm, &name).as_ref().and_then(Value::as_str) {
                    Some(n) => self.style_back(sh, &mut wb.styles, n),
                    None => self.base_cell(&k, &name, true).map(|c| c.style).unwrap_or_default(),
                };
                Arc::make_mut(&mut wb.sheets[i]).cells.set(at, c);
            }
        }
        let mut again = book;
        for (k, rows) in lines {
            let Some(i) = place(&k) else { continue };
            let l = self.lines_back(sh, &k, rows, &mut wb.styles);
            let s = Arc::make_mut(&mut wb.sheets[i]);
            let old = std::mem::replace(if rows { &mut s.rows } else { &mut s.cols }, l);
            // a hidden row is left out of some functions' sums
            let hid = |m: &BTreeMap<u32, LineInfo>| m.iter().filter(|x| x.1.hidden).map(|x| *x.0).collect::<Vec<_>>();
            again |= hid(&old) != hid(if rows { &s.rows } else { &s.cols });
        }
        if !shells.is_empty() {
            let state = self.state(sh, WB, SHEETS);
            for k in shells {
                let (Some(i), Some(mut f)) = (place(&k), state.get(&k).cloned()) else { continue };
                f.insert("name".into(), json!(wb.sheets[i].name));
                let file = self.base_sheet(&k).cloned();
                let mut n = self.sheet_back(&k, f, file.as_deref());
                let s = Arc::make_mut(&mut wb.sheets[i]);
                own(s, &mut n);
                n.uid = s.uid;
                n.file_id = s.file_id;
                n.preserved = s.preserved.take();
                n.cells = std::mem::take(&mut s.cells);
                n.spill = std::mem::take(&mut s.spill);
                n.spill_ranges = std::mem::take(&mut s.spill_ranges);
                n.cell_pictures = std::mem::take(&mut s.cell_pictures);
                n.cols = std::mem::take(&mut s.cols);
                n.rows = std::mem::take(&mut s.rows);
                n.merges = std::mem::take(&mut s.merges);
                n.comments = std::mem::take(&mut s.comments);
                n.hyperlinks = std::mem::take(&mut s.hyperlinks);
                LISTS.iter().for_each(|l| list_copy(s, &mut n, l));
                *s = n;
            }
        }
        // columns of tables that go by their cells
        lists.extend(self.fitted.iter().filter(|k| changed.iter().any(|c| Some(c.0) == place(k))).map(|k| (k.clone(), "tables".to_string())));
        for (k, l) in lists {
            let i = if k == WB { Some(0) } else { place(&k) };
            let Some(i) = i else { continue };
            // the list by itself, so the rest is left as it is
            let mut m = bare(&wb, i, "");
            self.list_back(sh, &k, &l, &mut m, &keys, i);
            self.back_all(&mut m, &keys);
            if k == WB {
                wb.names = m.names;
                again = true;
                continue;
            }
            again |= l == "tables";
            let (from, to) = (&m.sheets[i], Arc::make_mut(&mut wb.sheets[i]));
            match l.as_str() {
                "comments" => to.comments.clone_from(&from.comments),
                "hyperlinks" => to.hyperlinks.clone_from(&from.hyperlinks),
                "cell_pictures" => to.cell_pictures.clone_from(&from.cell_pictures),
                l => list_copy(from, to, l),
            }
            if l == "tables" {
                self.fit(&mut wb, &keys);
                merges.push(k);
            }
        }
        for k in merges {
            let Some(i) = place(&k) else { continue };
            let s = Arc::make_mut(&mut wb.sheets[i]);
            s.merges = self.merges_back(sh, &k, s);
        }
        wb.refresh_equations();
        wb.edits = Default::default();
        let calc = if again { Recalc::All } else { Recalc::Cells(changed) };
        (wb, calc)
    }

    /// A picture came: the lists that wait for it.
    pub fn blob(&mut self, sh: &Shared, h: &str, b: Vec<u8>) -> Option<Workbook> {
        if hash(&b) != h {
            return None;
        }
        self.blobs.insert(h.into(), Arc::new(b));
        if !self.wanted.remove(h) {
            return None;
        }
        let mut ch = Changes::default();
        for k in &self.keys {
            for l in ["images", "cell_pictures"] {
                let m = Self::list_map(sh, k, l);
                let mut is = false;
                each(&m, |x, v| is |= x.ends_with("/data") && v == json!(h));
                if is {
                    ch.maps.insert(osada_sync::loro::ContainerTrait::id(&m), HashSet::new());
                }
            }
        }
        Some(self.take(sh, &ch).0)
    }
}

pub enum Recalc {
    All,
    Cells(Vec<(usize, CellRef)>),
}

fn i_of(key: &str) -> usize {
    key.parse().unwrap_or(usize::MAX)
}

/// The workbook with its styles in `t`, when it has another table (a file by itself, an old state
/// of this one gone on from): what has the same style has the same number then.
fn by_table(t: &StyleTable, w: &Arc<Workbook>) -> Arc<Workbook> {
    if t.len() <= w.styles.len() && t.iter().zip(w.styles.iter()).all(|(a, b)| a.1 == b.1) {
        return w.clone();
    }
    let mut t = t.clone();
    let to: Vec<StyleId> = w.styles.iter().map(|(_, s)| t.intern(s.clone())).collect();
    let to = |s: StyleId| to.get(s.0 as usize).copied().unwrap_or_default();
    let mut w = (**w).clone();
    for s in &mut w.sheets {
        let s = Arc::make_mut(s);
        let cells: Vec<(CellRef, StyleId)> = s.cells.iter().map(|(c, x)| (c, x.style)).collect();
        for (c, id) in cells {
            if to(id) != id {
                s.set_style(c, to(id));
            }
        }
        s.rows.values_mut().chain(s.cols.values_mut()).for_each(|l| l.style = l.style.map(to));
    }
    w.styles = t;
    Arc::new(w)
}

/// The workbook with nothing but one list of one sheet (and what tells a reference from a word).
fn bare(w: &Workbook, i: usize, list: &str) -> Workbook {
    let mut m = Workbook::new();
    m.sheets = w
        .sheets
        .iter()
        .enumerate()
        .map(|(j, s)| {
            let mut n = Sheet::new(s.name.clone());
            n.tables.clone_from(&s.tables);
            if i == j {
                match list {
                    "comments" => n.comments.clone_from(&s.comments),
                    "hyperlinks" => n.hyperlinks.clone_from(&s.hyperlinks),
                    "cell_pictures" => n.cell_pictures.clone_from(&s.cell_pictures),
                    l => list_copy(s, &mut n, l),
                }
            }
            Arc::new(n)
        })
        .collect();
    m.names.clone_from(&w.names);
    m
}

fn by_cell<T: serde::de::DeserializeOwned>(rows: Vec<Raw>, is: &mut Vec<bool>) -> BTreeMap<CellRef, T> {
    let mut out = BTreeMap::new();
    for (c, f) in rows {
        let v = lenient::<T>(f);
        is.push(v.is_some());
        if let (Some(c), Some(v)) = (c, v) {
            out.insert(c, v);
        }
    }
    out
}

/// What two people did to tables at once can leave them with one name, or with more or fewer
/// columns than they are wide, or one over the other. Excel wants none of that.
/// The sheets whose tables' columns are named by their cells for it, and the tables left out: sheet
/// and place.
fn fit_tables(wb: &mut Workbook) -> (HashSet<usize>, Vec<(usize, usize)>) {
    let (mut out, mut fitted) = (Vec::new(), HashSet::new());
    for i in 0..wb.sheets.len() {
        let s = &wb.sheets[i];
        let over = |n: usize| s.tables[..n].iter().any(|t| t.range.intersects(&s.tables[n].range));
        let odd = |n: usize| s.tables[n].columns.len() != s.tables[n].range.width() as usize;
        if !(0..s.tables.len()).any(|n| over(n) || odd(n)) {
            continue;
        }
        let s = Arc::make_mut(&mut wb.sheets[i]);
        for n in 0..s.tables.len() {
            let t = &s.tables[n];
            let (range, header) = (t.range, t.header_row);
            if t.columns.len() == range.width() as usize {
                continue;
            }
            fitted.insert(i);
            let mut old = t.columns.clone();
            let mut used: HashSet<String> = HashSet::new();
            let columns = (0..range.width())
                .map(|c| {
                    let head = s.cell(CellRef::new(range.start.row, range.start.col + c)).filter(|_| header).map(|c| c.value.display()).unwrap_or_default();
                    let mut name = if head.is_empty() { format!("Column{}", c + 1) } else { head };
                    while !used.insert(name.to_lowercase()) {
                        name.push('2');
                    }
                    match old.iter().position(|o| o.name.eq_ignore_ascii_case(&name)) {
                        Some(i) => old.remove(i),
                        None => gridcraft_engine::model::TableColumn { name, totals: Default::default(), totals_label: None, formula: None, unique_name: None, xml: None },
                    }
                })
                .collect();
            s.tables[n].columns = columns;
        }
        for n in (1..s.tables.len()).rev() {
            if s.tables[..n].iter().any(|t| t.range.intersects(&s.tables[n].range)) {
                s.tables.remove(n);
                out.push((i, n));
            }
        }
    }
    let mut used: HashSet<String> = HashSet::new();
    for i in 0..wb.sheets.len() {
        let again: Vec<usize> = wb.sheets[i].tables.iter().enumerate().filter(|(_, t)| !used.insert(t.name.to_lowercase())).map(|x| x.0).collect();
        for t in again {
            let name = wb.sheets[i].tables[t].name.clone();
            let mut n = 2;
            while !used.insert(format!("{name}_{n}").to_lowercase()) {
                n += 1;
            }
            Arc::make_mut(&mut wb.sheets[i]).tables[t].name = format!("{name}_{n}");
        }
    }
    (fitted, out)
}

fn replies_out(sh: &Shared, m: &LoroMap, id: &str, before: &Fields, now: Option<&Value>) -> LoroResult<bool> {
    let was = replies(before);
    let now: Vec<Value> = now.and_then(Value::as_array).cloned().unwrap_or_default();
    let from = pair_by(was.len(), now.len(), |i, j| was[i].1 == now[j], |_, _| false);
    let mut did = false;
    for (i, (k, _)) in was.iter().enumerate() {
        if !from.contains(&Some(i)) {
            put(m, &format!("{id}/r:{k}"), &Value::Null)?;
            did = true;
        }
    }
    let mut n = was.last().and_then(|w| w.0.get(..6)?.parse::<u32>().ok()).map_or(0, |n| n + 1);
    for (j, r) in now.iter().enumerate() {
        if from[j].is_none() {
            put(m, &format!("{id}/r:{n:06}.{}", sh.id()), r)?;
            n += 1;
            did = true;
        }
    }
    Ok(did)
}

/// What a workbook is to everybody, as JSON to compare.
pub fn canonical(w: &Workbook) -> Value {
    let look = |id: StyleId| serde_json::to_value(w.styles.get(id)).unwrap_or_default();
    let line = |m: &BTreeMap<u32, LineInfo>| -> Value {
        m.iter()
            .map(|(i, l)| {
                let mut f = line_fields(l);
                if let Some(s) = l.style {
                    f.insert("style".into(), look(s));
                }
                (i.to_string(), json!(f))
            })
            .collect::<serde_json::Map<_, _>>()
            .into()
    };
    let sheets: Vec<Value> = w
        .sheets
        .iter()
        .map(|s| {
            let mut o = json!(shell_fields(s));
            let cells: serde_json::Map<String, Value> = s
                .cells
                .iter()
                .map(|(c, x)| {
                    let v = match (&x.formula, &x.py) {
                        (Some(f), _) => json!([f.text, f.array, f.dynamic]),
                        (_, Some(p)) => json!([p.code, p.object]),
                        _ => json!(x.value),
                    };
                    (c.a1(), json!([v, look(x.style)]))
                })
                .collect();
            o["cells"] = cells.into();
            o["rows"] = line(&s.rows);
            o["cols"] = line(&s.cols);
            let mut merges: Vec<String> = s.merges.iter().map(RangeRef::a1).collect();
            merges.sort();
            o["merges"] = json!(merges);
            for l in LISTS {
                let mut rows = list_rows(s, l);
                rows.iter_mut().for_each(|r| { r.remove("data_index"); });
                o[*l] = json!(rows);
            }
            let by = |f: Vec<(CellRef, Fields)>| json!(f.into_iter().map(|(c, f)| (c.a1(), f)).collect::<BTreeMap<_, _>>());
            o["comments"] = by(s.comments.iter().map(|(c, v)| { let mut f = fields(v); split_comment(&mut f); (*c, f) }).collect());
            o["hyperlinks"] = by(s.hyperlinks.iter().map(|(c, v)| (*c, fields(v))).collect());
            o["cell_pictures"] = by(s.cell_pictures.iter().map(|(c, v)| (*c, fields(&**v))).collect());
            o
        })
        .collect();
    json!({ "sheets": sheets, "names": w.names.iter().map(fields).collect::<Vec<_>>(), "wb": wb_fields(w), "vba": w.vba_project.is_some() })
}
