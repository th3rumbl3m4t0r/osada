//! DeckCraft's presentation in a room. The file it began with is known to everybody; the room has
//! what was changed on it. A slide, a layout and a master are a tree each: one map of records, with
//! a shape, a table's row, column and cell, an animation, a comment each a record, its fields by
//! `{record}/{field}`, whether it is there by `{record}/`, its place among its like by `/#` and
//! the group (master, comment) it is in by `/^`. So two people changing two shapes, or two things of
//! one, both have their way. A text is a text of the room's from the first change of it on (text.rs).
//! What the model has goes over by its serde names: a field a later DeckCraft adds needs nothing here.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use deckcraft_engine::model::table::{Cell, Row, Table};
use deckcraft_engine::model::text::TextBody;
use deckcraft_engine::model::{
    Animation, Comment, InkStroke, Layout, LayoutId, Master, MasterId, MediaId, MediaItem, Presentation, Section, Shape, ShapeId, ShapeKind, Slide, SlideId,
};
use osada_sync::loro::{ContainerID, LoroMap, LoroResult, LoroText, ValueOrContainer};
use osada_sync::node::pair_by;
use osada_sync::rich::{self, Rich, PARA};
use osada_sync::rows::{fields, lenient, ordered, plain, Fields, Rows, ORDER};
use osada_sync::shared::{Changes, Shared};
use osada_sync::value::{from_loro, to_loro};
use serde_json::{json, Value};

mod align;
mod app;
mod comments;
mod text;
pub use align::align;
pub use app::{app_id, frame, hosted, others, tick};
#[cfg(target_arch = "wasm32")]
pub use osada_host::web::ticker;

/// The model's shape in Loro: a client with another can't join.
pub const SHAPE: u32 = 1;

/// The tree of the presentation itself: its slides, masters, layouts, sections, media.
const ALL: &str = "p";
/// The group a record is in.
const IN: &str = "^";
/// The notes of a slide.
const NOTES: &str = "n";

pub fn hash(b: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

/// A tree of the presentation as records.
#[derive(Default)]
struct Flat<'a> {
    /// In their order; true: one that can be there or not (the others are with what they are of).
    recs: Vec<(String, Fields, bool)>,
    texts: Vec<(String, &'a TextBody)>,
}

/// The records of a tree as the file and the room together have them.
#[derive(Clone, Default)]
struct State {
    recs: HashMap<String, Fields>,
    there: HashMap<String, bool>,
}

impl State {
    fn is(&self, rec: &str) -> bool {
        self.there.get(rec).copied().unwrap_or(false)
    }
    /// The records there are of a kind, by the group they are in, each group in its order.
    fn by_group(&self, kind: impl Fn(&str) -> bool) -> HashMap<String, Vec<String>> {
        let mut out: HashMap<String, Vec<(f64, String)>> = HashMap::new();
        for (r, f) in &self.recs {
            if self.is(r) && kind(r) {
                let g = f.get(IN).and_then(Value::as_str).unwrap_or("");
                out.entry(g.into()).or_default().push((f.get(ORDER).and_then(Value::as_f64).unwrap_or(0.0), r.clone()));
            }
        }
        out.into_iter()
            .map(|(g, mut v)| {
                v.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                (g, v.into_iter().map(|x| x.1).collect())
            })
            .collect()
    }
}

/// The names of what has none in the model, by tree and list, in the list's order.
type Names = HashMap<String, Vec<String>>;

/// The parts of a tree that are lists of their own.
#[derive(Default)]
struct Body<'a> {
    own: Fields,
    shapes: &'a [Shape],
    anims: &'a [Animation],
    comments: &'a [Comment],
    notes: Option<&'a TextBody>,
}

/// The presentation as the room has it, and the model it was made of.
pub struct Deck {
    base: Arc<Presentation>,
    base_names: HashMap<String, Names>,
    base_state: HashMap<String, Rc<State>>,
    shown: Arc<Presentation>,
    names: HashMap<String, Names>,
    pub uploads: Vec<(String, Arc<Vec<u8>>)>,
    pub wanted: HashSet<String>,
    blobs: HashMap<String, Arc<Vec<u8>>>,
    pub others: osada_host::Who,
}

fn tree_map(sh: &Shared, tree: &str) -> LoroMap {
    sh.doc.get_map(format!("t:{tree}"))
}
fn text_name(tree: &str, rec: &str) -> String {
    format!("x:{tree}:{rec}")
}
fn put(m: &LoroMap, k: &str, v: &Value) -> LoroResult<()> {
    m.insert(k, to_loro(v))
}
fn num(s: &str) -> Option<u32> {
    s.parse().ok()
}

// ---- the model as records ------------------------------------------------------------------------

fn slide_tree(id: SlideId) -> String {
    format!("s{id}")
}
fn master_tree(id: MasterId) -> String {
    format!("m{id}")
}
fn layout_tree(id: LayoutId) -> String {
    format!("y{id}")
}
const NOTES_MASTER: &str = "n";
const HANDOUT: &str = "h";

fn slide_body(s: &Slide) -> Body<'_> {
    let mut own = s.clone();
    (own.shapes, own.animations, own.comments, own.notes) = Default::default();
    let mut own = fields(&own);
    own.retain(|k, _| !matches!(k.as_str(), "id" | "shapes" | "animations" | "comments" | "notes"));
    own.insert("notes".into(), json!(text_fields(&s.notes)));
    Body { own, shapes: &s.shapes, anims: &s.animations, comments: &s.comments, notes: Some(&s.notes) }
}
fn layout_body(l: &Layout) -> Body<'_> {
    let mut own = l.clone();
    own.shapes = Vec::new();
    let mut own = fields(&own);
    own.retain(|k, _| !matches!(k.as_str(), "id" | "shapes"));
    Body { own, shapes: &l.shapes, ..Default::default() }
}
fn master_body(m: &Master) -> Body<'_> {
    let mut own = m.clone();
    (own.shapes, own.layouts) = Default::default();
    let mut own = fields(&own);
    own.retain(|k, _| !matches!(k.as_str(), "shapes" | "layouts"));
    Body { own, shapes: &m.shapes, ..Default::default() }
}
/// The presentation without what is records and trees.
fn alone(p: &Presentation) -> Presentation {
    let mut o = p.clone();
    (o.slides, o.masters, o.media, o.sections) = Default::default();
    (o.notes_master, o.handout_master, o.next_id) = Default::default();
    o
}
fn own_fields(p: &Presentation) -> Fields {
    let mut f = fields(&alone(p));
    f.retain(|k, _| !matches!(k.as_str(), "slides" | "masters" | "media" | "sections" | "notesMaster" | "handoutMaster" | "nextId"));
    f
}

/// What a text body has besides its text.
fn text_fields(b: &TextBody) -> Fields {
    let mut f = fields(&TextBody { paragraphs: Vec::new(), ..b.clone() });
    f.remove("paragraphs");
    f
}
fn text_back(f: Option<Value>, paragraphs: Vec<deckcraft_engine::model::Paragraph>) -> TextBody {
    let f: Fields = f.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    TextBody { paragraphs, ..lenient(f).unwrap_or_default() }
}

/// A shape's own fields, its kind's by `kind/…`; what is in it (children, rows, strokes) and its
/// text's characters are elsewhere.
fn shape_fields(s: &Shape) -> Fields {
    let mut t = Shape { text: None, kind: ShapeKind::Shape, diagram: s.diagram.clone(), ..s.clone() };
    t.id = ShapeId(0);
    let mut f = fields(&t);
    f.remove("id");
    f.remove("kind");
    let kind = match &s.kind {
        ShapeKind::Group { child, .. } => fields(&ShapeKind::Group { children: Vec::new(), child: *child }),
        ShapeKind::Table(t) => fields(&ShapeKind::Table(Table { cols: Vec::new(), rows: Vec::new(), ..t.clone() })),
        ShapeKind::Ink { .. } => fields(&ShapeKind::Ink { strokes: Vec::new() }),
        k => fields(k),
    };
    f.extend(kind.into_iter().filter(|(k, _)| !matches!(k.as_str(), "children" | "cols" | "rows" | "strokes")).map(|(k, v)| (format!("kind/{k}"), v)));
    if let Some(b) = &s.text {
        f.insert("text".into(), json!(text_fields(b)));
    }
    f
}
/// (Its text is put in by who reads it.)
fn shape_back(rec: &str, f: Fields) -> Shape {
    let mut o = Fields::new();
    let mut kind = serde_json::Map::new();
    for (k, v) in f {
        match k.strip_prefix("kind/") {
            Some(k) => { kind.insert(k.into(), plain(v)); }
            None if k == "text" || k == IN || k == ORDER => {}
            None => { o.insert(k, v); }
        }
    }
    match kind.get("type").and_then(Value::as_str) {
        Some("group") => { kind.insert("children".into(), json!([])); }
        Some("ink") => { kind.insert("strokes".into(), json!([])); }
        _ => {}
    }
    let kind = serde_json::from_value(Value::Object(kind)).unwrap_or(ShapeKind::Shape);
    let s: Shape = lenient(o).unwrap_or_default();
    Shape { id: ShapeId(num(rec).unwrap_or(0)), kind, ..s }
}

/// Rows and columns put in and taken out by one while another merges cells can leave merges that
/// reach over the edge, over each other, or that nothing covers: the table with what is left of
/// them (none: nothing is wrong with it).
fn fitted(t: &Table) -> Option<Table> {
    let (h, w) = (t.rows.len(), t.cols.len());
    if t.rows.iter().flat_map(|r| &r.cells).all(|c| c.grid_span <= 1 && c.row_span <= 1 && !c.is_covered()) {
        return None;
    }
    let mut by = vec![vec![None; w]; h];
    let mut out = t.clone();
    for r in 0..h {
        for c in 0..w.min(t.rows[r].cells.len()) {
            let x = &t.rows[r].cells[c];
            let (mut gs, mut rs) = (1, 1);
            if by[r][c].is_none() && !x.is_covered() {
                let free = |by: &Vec<Vec<Option<(usize, usize)>>>, r: usize, c: usize| r < h && c < w && by[r][c].is_none();
                while gs < x.grid_span.max(1) as usize && free(&by, r, c + gs) { gs += 1 }
                while rs < x.row_span.max(1) as usize && (c..c + gs).all(|c| free(&by, r + rs, c)) { rs += 1 }
                if gs * rs > 1 {
                    by.iter_mut().skip(r).take(rs).for_each(|l| l[c..c + gs].fill(Some((r, c))));
                }
            }
            let y = &mut out.rows[r].cells[c];
            let (hm, vm) = by[r][c].map_or((false, false), |(a, b)| (b < c, a < r));
            if hm || vm {
                (y.h_merge, y.v_merge) = (hm, vm);
            } else {
                (y.h_merge, y.v_merge) = (false, false);
                // (0 and 1 are one)
                if x.is_covered() || gs as u32 != x.grid_span.max(1) { y.grid_span = gs as u32 }
                if x.is_covered() || rs as u32 != x.row_span.max(1) { y.row_span = rs as u32 }
            }
        }
    }
    (out != *t).then_some(out)
}

fn cell_fields(c: &Cell) -> Fields {
    let mut f = fields(&Cell { text: TextBody::default(), ..c.clone() });
    f.insert("text".into(), json!(text_fields(&c.text)));
    f
}

fn row_list(shape: &str) -> String {
    format!("{shape}:r")
}
fn col_list(shape: &str) -> String {
    format!("{shape}:k")
}
fn ink_list(shape: &str) -> String {
    format!("{shape}:i")
}
fn cell_rec(shape: &str, row: &str, col: &str) -> String {
    format!("{shape}:c:{row}:{col}")
}

fn listed(names: &Names, list: &str, n: usize) -> Vec<String> {
    let mut v = names.get(list).cloned().unwrap_or_default();
    // (never: each list has as many)
    v.resize_with(n, || "?".into());
    v
}

fn flat_shapes<'a>(shapes: &'a [Shape], group: &str, names: &Names, out: &mut Flat<'a>, depth: usize) {
    for s in shapes {
        let rec = s.id.to_string();
        let mut f = shape_fields(s);
        if !group.is_empty() {
            f.insert(IN.into(), json!(group));
        }
        if let Some(b) = &s.text {
            out.texts.push((rec.clone(), b));
        }
        out.recs.push((rec.clone(), f, true));
        match &s.kind {
            ShapeKind::Group { children, .. } if depth < 64 => flat_shapes(children, &rec, names, out, depth + 1),
            ShapeKind::Table(t) => {
                let (rl, kl) = (row_list(&rec), col_list(&rec));
                let (rows, cols) = (listed(names, &rl, t.rows.len()), listed(names, &kl, t.cols.len()));
                for (w, c) in t.cols.iter().zip(&cols) {
                    out.recs.push((format!("{kl}:{c}"), [("w".to_string(), json!(w)), (IN.into(), json!(kl))].into(), true));
                }
                for (r, name) in t.rows.iter().zip(&rows) {
                    let mut f = fields(&Row { cells: Vec::new(), ..r.clone() });
                    f.remove("cells");
                    f.insert(IN.into(), json!(rl));
                    out.recs.push((format!("{rl}:{name}"), f, true));
                    for (c, col) in r.cells.iter().zip(&cols) {
                        let rec = cell_rec(&rec, name, col);
                        out.texts.push((rec.clone(), &c.text));
                        out.recs.push((rec, cell_fields(c), false));
                    }
                }
            }
            ShapeKind::Ink { strokes } => {
                let l = ink_list(&rec);
                for (k, name) in strokes.iter().zip(listed(names, &l, strokes.len())) {
                    let mut f = fields(k);
                    f.insert(IN.into(), json!(l));
                    out.recs.push((format!("{l}:{name}"), f, true));
                }
            }
            _ => {}
        }
    }
}

fn flat_comments(comments: &[Comment], of: &str, names: &Names, out: &mut Flat, depth: usize) {
    for (c, name) in comments.iter().zip(listed(names, of, comments.len())) {
        let rec = format!("c{name}");
        let mut f = fields(&Comment { replies: Vec::new(), ..c.clone() });
        f.remove("replies");
        f.insert(IN.into(), json!(of));
        out.recs.push((rec.clone(), f, true));
        if depth < 64 {
            flat_comments(&c.replies, &format!("c{name}"), names, out, depth + 1);
        }
    }
}

fn flat<'a>(b: &Body<'a>, names: &Names) -> Flat<'a> {
    let mut out = Flat::default();
    out.recs.push((String::new(), b.own.clone(), false));
    flat_shapes(b.shapes, "", names, &mut out, 0);
    for (a, name) in b.anims.iter().zip(listed(names, "a", b.anims.len())) {
        let mut f = fields(a);
        f.insert(IN.into(), json!("a"));
        out.recs.push((format!("a{name}"), f, true));
    }
    flat_comments(b.comments, "c", names, &mut out, 0);
    if let Some(n) = b.notes {
        out.texts.push((NOTES.into(), n));
    }
    out
}

// ---- names -------------------------------------------------------------------------------------

/// Names for the list: of the ones that were there what they had, `new` for the others.
fn name_list<T: PartialEq>(names: &mut Names, was: &Names, list: &str, old: &[T], now: &[T], alike: impl Fn(&T, &T) -> bool, new: &mut dyn FnMut() -> String) -> Vec<Option<usize>> {
    let from = if old.len() == now.len() && old.iter().zip(now).filter(|(a, b)| a != b).count() <= 1 {
        (0..now.len()).map(Some).collect()
    } else {
        pair_by(old.len(), now.len(), |a, b| old[a] == now[b], |a, b| alike(&old[a], &now[b]))
    };
    let had = listed(was, list, old.len());
    let v = from.iter().map(|f| f.map_or_else(&mut *new, |i| had[i].clone())).collect();
    names.insert(list.into(), v);
    from
}

fn name_shapes(names: &mut Names, was: &Names, old: &HashMap<ShapeId, &Shape>, now: &[Shape], new: &mut dyn FnMut() -> String, depth: usize) {
    for s in now {
        let rec = s.id.to_string();
        let o = old.get(&s.id).map(|o| &o.kind);
        match &s.kind {
            ShapeKind::Group { children, .. } if depth < 64 => name_shapes(names, was, old, children, new, depth + 1),
            ShapeKind::Table(t) => {
                let none = Table { cols: Vec::new(), rows: Vec::new(), ..t.clone() };
                let o = match o { Some(ShapeKind::Table(o)) => o, _ => &none };
                let rows = if o.cols.len() == t.cols.len() || o.rows.len() != t.rows.len() {
                    name_list(names, was, &row_list(&rec), &o.rows, &t.rows, |_, _| true, new)
                } else {
                    // (each has another number of cells now)
                    names.insert(row_list(&rec), listed(was, &row_list(&rec), o.rows.len()));
                    (0..t.rows.len()).map(Some).collect()
                };
                // a column is what its cells are
                let col = |t: &Table, rows: &[usize], c: usize| -> Vec<Option<Cell>> { rows.iter().map(|r| t.rows.get(*r).and_then(|r| r.cells.get(c)).cloned()).collect() };
                if o.cols.len() == t.cols.len() {
                    names.insert(col_list(&rec), listed(was, &col_list(&rec), o.cols.len()));
                } else {
                    let (a, b): (Vec<usize>, Vec<usize>) = rows.iter().enumerate().filter_map(|(b, a)| Some(((*a)?, b))).unzip();
                    let a: Vec<_> = (0..o.cols.len()).map(|c| col(o, &a, c)).collect();
                    let b: Vec<_> = (0..t.cols.len()).map(|c| col(t, &b, c)).collect();
                    name_list(names, was, &col_list(&rec), &a, &b, |_, _| true, new);
                }
            }
            ShapeKind::Ink { strokes } => {
                let o: &[InkStroke] = match o { Some(ShapeKind::Ink { strokes }) => strokes, _ => &[] };
                name_list(names, was, &ink_list(&rec), o, strokes, |_, _| false, new);
            }
            _ => {}
        }
    }
}

fn name_comments(names: &mut Names, was: &Names, of: &str, old: &[Comment], now: &[Comment], new: &mut dyn FnMut() -> String, depth: usize) {
    let from = name_list(names, was, of, old, now, |a, b| a.date == b.date && a.author == b.author, new);
    let here = listed(names, of, now.len());
    for ((c, name), f) in now.iter().zip(here).zip(from) {
        let o = f.and_then(|i| old.get(i)).map_or(&[][..], |c| &c.replies);
        if depth < 64 && !(o.is_empty() && c.replies.is_empty()) {
            name_comments(names, was, &format!("c{name}"), o, &c.replies, new, depth + 1);
        }
    }
}

fn all_shapes<'a>(v: &'a [Shape], out: &mut HashMap<ShapeId, &'a Shape>, depth: usize) {
    for s in v {
        out.insert(s.id, s);
        if depth < 64 {
            all_shapes(s.children(), out, depth + 1);
        }
    }
}

fn name_body(was: &Names, old: Option<&Body>, now: &Body, new: &mut dyn FnMut() -> String) -> Names {
    let mut names = Names::new();
    let none = Body::default();
    let old = old.unwrap_or(&none);
    let mut by = HashMap::new();
    all_shapes(old.shapes, &mut by, 0);
    name_shapes(&mut names, was, &by, now.shapes, new, 0);
    name_list(&mut names, was, "a", old.anims, now.anims, |a, b| a.shape == b.shape && a.effect == b.effect, new);
    name_comments(&mut names, was, "c", old.comments, now.comments, new, 0);
    names
}

/// The names in the file: by place.
fn file_names(b: &Body) -> Names {
    let mut names = name_body(&Names::new(), None, b, &mut String::new);
    let mut n = 0;
    // (comments' replies are under their comment's name, which is empty so far)
    fn comments(names: &mut Names, of: &str, v: &[Comment], n: &mut usize, depth: usize) {
        let l: Vec<String> = v.iter().map(|_| { *n += 1; format!("b{}", *n - 1) }).collect();
        names.insert(of.into(), l.clone());
        for (c, name) in v.iter().zip(l) {
            if !c.replies.is_empty() && depth < 64 {
                comments(names, &format!("c{name}"), &c.replies, n, depth + 1);
            }
        }
    }
    names.retain(|k, _| !k.starts_with('c'));
    names.values_mut().for_each(|v| v.iter_mut().enumerate().for_each(|(i, x)| *x = format!("b{i}")));
    comments(&mut names, "c", b.comments, &mut n, 0);
    names
}

// ---- the room ------------------------------------------------------------------------------------

/// The body of a tree of the presentation.
fn body<'a>(p: &'a Presentation, tree: &str) -> Option<Body<'a>> {
    let id = || num(tree.get(1..)?);
    match tree.as_bytes().first()? {
        b's' => { let id = SlideId(id()?); p.slides.iter().find(|s| s.id == id).map(|s| slide_body(s)) }
        b'm' => { let id = MasterId(id()?); p.masters.iter().find(|m| m.id == id).map(|m| master_body(m)) }
        b'y' => { let id = LayoutId(id()?); p.masters.iter().find_map(|m| m.layout(id)).map(layout_body) }
        b'n' => p.notes_master.as_deref().map(master_body),
        b'h' => p.handout_master.as_deref().map(master_body),
        _ => None,
    }
}

/// Every tree of a presentation.
fn trees(p: &Presentation) -> Vec<String> {
    let mut v: Vec<String> = p.slides.iter().map(|s| slide_tree(s.id)).collect();
    for m in &p.masters {
        v.push(master_tree(m.id));
        v.extend(m.layouts.iter().map(|l| layout_tree(l.id)));
    }
    v.extend(p.notes_master.iter().map(|_| NOTES_MASTER.to_string()));
    v.extend(p.handout_master.iter().map(|_| HANDOUT.to_string()));
    v
}

fn media_same(a: &[MediaItem], b: &[MediaItem]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.id == b.id && Arc::ptr_eq(&a.data, &b.data) && a.name == b.name && a.content_type == b.content_type && a.link == b.link)
}
/// Which slides, masters and media there are, their order, and what is the presentation's own.
fn top_same(a: &Presentation, b: &Presentation) -> bool {
    let masters = |p: &Presentation| p.masters.iter().map(|m| (m.id, m.layouts.iter().map(|l| l.id).collect::<Vec<_>>())).collect::<Vec<_>>();
    a.slides.len() == b.slides.len()
        && a.slides.iter().zip(&b.slides).all(|(a, b)| a.id == b.id)
        && a.sections == b.sections
        && a.notes_master.is_some() == b.notes_master.is_some()
        && a.handout_master.is_some() == b.handout_master.is_some()
        && media_same(&a.media, &b.media)
        && masters(a) == masters(b)
        && alone(a) == alone(b)
}

fn walk(v: &[Shape], f: &mut impl FnMut(u32)) {
    for s in v {
        f(s.id.0);
        walk(s.children(), f);
    }
}

impl Deck {
    fn of(base: Arc<Presentation>) -> Deck {
        let mut names = HashMap::new();
        for t in trees(&base) {
            if let Some(b) = body(&base, &t) {
                names.insert(t, file_names(&b));
            }
        }
        names.insert(ALL.into(), [("e".to_string(), (0..base.sections.len()).map(|i| format!("b{i}")).collect())].into());
        Deck {
            shown: base.clone(),
            base_names: names.clone(),
            base_state: HashMap::new(),
            names,
            uploads: Vec::new(),
            wanted: HashSet::new(),
            blobs: HashMap::new(),
            others: Default::default(),
            base,
        }
    }

    /// The presentation's own records.
    fn flat_top(&mut self, p: &Presentation, names: &Names) -> Flat<'static> {
        let mut out = Flat::default();
        out.recs.push((String::new(), own_fields(p), false));
        let sections = listed(names, "e", p.sections.len());
        let mut of: HashMap<SlideId, String> = HashMap::new();
        for (s, name) in p.sections.iter().zip(&sections) {
            out.recs.push((format!("e{name}"), [("name".to_string(), json!(s.name)), (IN.into(), json!("e"))].into(), true));
            s.slides.iter().for_each(|id| { of.entry(*id).or_insert_with(|| format!("e{name}")); });
        }
        for s in &p.slides {
            let mut f: Fields = [(IN.to_string(), json!("s"))].into();
            f.extend(of.get(&s.id).map(|e| ("in".to_string(), json!(e))));
            out.recs.push((slide_tree(s.id), f, true));
        }
        for m in &p.masters {
            let t = master_tree(m.id);
            out.recs.push((t.clone(), [(IN.to_string(), json!("m"))].into(), true));
            for l in &m.layouts {
                out.recs.push((layout_tree(l.id), [(IN.to_string(), json!(t))].into(), true));
            }
        }
        for (there, t) in [(p.notes_master.is_some(), NOTES_MASTER), (p.handout_master.is_some(), HANDOUT)] {
            if there {
                out.recs.push((t.into(), [(IN.to_string(), json!("-"))].into(), true));
            }
        }
        for m in &p.media {
            let mut f = fields(&MediaItem { data: Arc::default(), ..m.clone() });
            f.remove("id");
            f.insert("data".into(), json!(self.media_name(m)));
            f.insert(IN.into(), json!("d"));
            out.recs.push((format!("d{}", m.id), f, true));
        }
        out
    }
    /// The name of a medium's bytes: `b` when they are the file's by its id.
    fn media_name(&mut self, m: &MediaItem) -> String {
        if self.base.media.iter().any(|b| b.id == m.id && Arc::ptr_eq(&b.data, &m.data)) {
            return "b".into();
        }
        if m.data.is_empty() {
            return String::new();
        }
        let at = Arc::as_ptr(&m.data);
        if let Some((h, _)) = self.blobs.iter().find(|(_, x)| Arc::as_ptr(x) == at) {
            return h.clone();
        }
        let h = hash(&m.data);
        self.blobs.entry(h.clone()).or_insert_with(|| m.data.clone());
        h
    }
    fn media_back(&mut self, id: MediaId, name: &str) -> Arc<Vec<u8>> {
        if name == "b" {
            return self.base.media.iter().find(|m| m.id == id).map(|m| m.data.clone()).unwrap_or_default();
        }
        if name.is_empty() {
            return Arc::default();
        }
        match self.blobs.get(name) {
            Some(b) => b.clone(),
            None => {
                self.wanted.insert(name.into());
                Arc::default()
            }
        }
    }

    fn file_state(&mut self, tree: &str) -> Rc<State> {
        if let Some(s) = self.base_state.get(tree) {
            return s.clone();
        }
        let names = self.base_names.get(tree).cloned().unwrap_or_default();
        let base = self.base.clone();
        let f = if tree == ALL { Some(self.flat_top(&base, &names)) } else { body(&base, tree).map(|b| flat(&b, &names)) };
        let mut s = State::default();
        for (i, (rec, mut f, there)) in f.map(|f| f.recs).unwrap_or_default().into_iter().enumerate() {
            if there {
                f.insert(ORDER.into(), json!((i + 1) as f64));
                s.there.insert(rec.clone(), true);
            }
            s.recs.insert(rec, f);
        }
        let s = Rc::new(s);
        self.base_state.insert(tree.into(), s.clone());
        s
    }
    fn state(&mut self, sh: &Shared, tree: &str) -> State {
        let mut s = (*self.file_state(tree)).clone();
        tree_map(sh, tree).for_each(|k, v| {
            let (Some((rec, field)), ValueOrContainer::Value(v)) = (k.split_once('/'), v) else { return };
            let v = from_loro(&v);
            if field.is_empty() {
                s.there.insert(rec.into(), v == json!(true));
                return;
            }
            let r = match s.recs.get_mut(rec) {
                Some(r) => r,
                None => s.recs.entry(rec.into()).or_default(),
            };
            if v.is_null() {
                r.remove(field);
            } else {
                r.insert(field.into(), v);
            }
        });
        s
    }
    fn file_shape(&self, tree: &str, rec: &str) -> Option<&Shape> {
        deckcraft_engine::model::find_shape(body(&self.base, tree)?.shapes, ShapeId(num(rec)?))
    }
    /// The file's text of a record.
    fn file_text(&self, tree: &str, rec: &str) -> Option<&TextBody> {
        let b = body(&self.base, tree)?;
        if rec == NOTES {
            return b.notes;
        }
        let names = self.base_names.get(tree)?;
        // (the shape first: the rest of a big slide need not be looked at)
        let id = ShapeId(num(rec.split(':').next()?)?);
        let s = deckcraft_engine::model::find_shape(b.shapes, id)?;
        if !rec.contains(':') {
            return s.text.as_ref();
        }
        let ShapeKind::Table(t) = &s.kind else { return None };
        let mut p = rec.splitn(3, ':').nth(2)?.split(':');
        let (r, c) = (p.next()?, p.next()?);
        let shape = id.to_string();
        let at = |list: String, n: &str| names.get(&list)?.iter().position(|x| x == n);
        t.rows.get(at(row_list(&shape), r)?)?.cells.get(at(col_list(&shape), c)?).map(|c| &c.text)
    }

    pub fn seed(sh: &Shared, p: &Arc<Presentation>) -> LoroResult<Deck> {
        // (the file is all there is; a room has a beginning all the same)
        put(&sh.doc.get_map("room"), "shape", &json!(SHAPE))?;
        sh.commit_seed();
        Ok(Deck::of(p.clone()))
    }

    pub fn attach(sh: &Shared, p: &Arc<Presentation>) -> Deck {
        let mut d = Deck::of(p.clone());
        let top = d.state(sh, ALL);
        let mut touched: BTreeSet<String> = BTreeSet::new();
        for t in top.recs.keys().filter(|t| top.is(t) && matches!(t.as_bytes().first(), Some(b's' | b'm' | b'y' | b'n' | b'h'))) {
            let any = !tree_map(sh, t).is_empty() || body(p, t).is_none_or(|b| {
                let f = flat(&b, d.base_names.get(t).unwrap_or(&Names::new()));
                f.texts.iter().any(|(r, _)| sh.founded(&text_name(t, r)))
            });
            if any {
                touched.insert(t.clone());
            }
        }
        let all = !tree_map(sh, ALL).is_empty();
        d.shown = d.made(sh, all, &touched);
        d
    }

    /// The last id of a band anybody has made, there or not any more.
    pub fn last_id(&mut self, sh: &Shared, band: u32) -> u32 {
        let mut last = 0;
        let mut see = |s: &str| {
            if let Some(n) = num(s).filter(|n| n >> 20 == band >> 20) {
                last = last.max(n);
            }
        };
        // in the file, from a room it was in before
        let mut file = |n: u32| see(&n.to_string());
        for s in &self.base.slides {
            file(s.id.0);
            walk(&s.shapes, &mut file);
        }
        for m in self.base.masters.iter().chain(&self.base.notes_master).chain(&self.base.handout_master) {
            file(m.id.0);
            walk(&m.shapes, &mut file);
            for l in &m.layouts {
                file(l.id.0);
                walk(&l.shapes, &mut file);
            }
        }
        self.base.media.iter().for_each(|m| file(m.id.0));
        let top = self.state(sh, ALL);
        for t in top.recs.keys() {
            see(t.get(1..).unwrap_or(""));
            if matches!(t.as_bytes().first(), Some(b's' | b'm' | b'y' | b'n' | b'h')) {
                tree_map(sh, t).for_each(|k, _| see(k.split(['/', ':']).next().unwrap_or("")));
            }
        }
        last
    }

    /// What the app's presentation has that the room has not.
    pub fn out(&mut self, sh: &Shared, new: &Arc<Presentation>) -> LoroResult<bool> {
        if Arc::ptr_eq(new, &self.shown) {
            return Ok(false);
        }
        let old = self.shown.clone();
        let mut did = false;
        if !top_same(&old, new) {
            let was = self.names.get(ALL).cloned().unwrap_or_default();
            let mut names = Names::new();
            let mut e = || sh.id();
            name_list(&mut names, &was, "e", &old.sections, &new.sections, |a, b| a.name == b.name || a.slides == b.slides, &mut e);
            let (a, b) = (self.flat_top(&old, &was), self.flat_top(new, &names));
            for (r, f, _) in &b.recs {
                // bytes nobody has yet
                if let Some(h) = f.get("data").and_then(Value::as_str).filter(|h| h.len() == 64 && r.starts_with('d')) {
                    if a.recs.iter().find(|x| x.0 == *r).and_then(|x| x.1.get("data")) != f.get("data") {
                        self.uploads.extend(self.blobs.get(h).map(|b| (h.to_string(), b.clone())));
                    }
                }
            }
            did |= self.tree_out(sh, ALL, Some(a), b)?;
            self.names.insert(ALL.into(), names);
        }
        // the slides and masters that are not the very same
        let mut todo: Vec<String> = Vec::new();
        let had: HashMap<SlideId, &Arc<Slide>> = old.slides.iter().map(|s| (s.id, s)).collect();
        todo.extend(new.slides.iter().filter(|s| had.get(&s.id).is_none_or(|o| !Arc::ptr_eq(o, s))).map(|s| slide_tree(s.id)));
        for m in &new.masters {
            let o = old.masters.iter().find(|o| o.id == m.id);
            if o.is_some_and(|o| Arc::ptr_eq(o, m)) {
                continue;
            }
            todo.push(master_tree(m.id));
            todo.extend(m.layouts.iter().filter(|l| o.and_then(|o| o.layout(l.id)) != Some(l)).map(|l| layout_tree(l.id)));
        }
        let other = |a: &Option<Arc<Master>>, b: &Option<Arc<Master>>| b.as_ref().is_some_and(|b| a.as_ref().is_none_or(|a| !Arc::ptr_eq(a, b)));
        if other(&old.notes_master, &new.notes_master) {
            todo.push(NOTES_MASTER.into());
        }
        if other(&old.handout_master, &new.handout_master) {
            todo.push(HANDOUT.into());
        }
        for t in todo {
            let (a, Some(b)) = (body(&old, &t), body(new, &t)) else { continue };
            let was = self.names.get(&t).cloned().unwrap_or_default();
            let names = name_body(&was, a.as_ref(), &b, &mut || sh.id());
            let a = a.map(|a| flat(&a, &was));
            let b = flat(&b, &names);
            did |= self.tree_out(sh, &t, a, b)?;
            self.names.insert(t, names);
        }
        self.shown = new.clone();
        Ok(did)
    }

    fn tree_out(&mut self, sh: &Shared, tree: &str, old: Option<Flat>, new: Flat) -> LoroResult<bool> {
        let old = old.unwrap_or_default();
        let a: HashMap<&str, &Fields> = old.recs.iter().map(|r| (r.0.as_str(), &r.1)).collect();
        // the texts first, those of the file's not in the room yet to begin with (its names have to
        // be known for that)
        self.file_state(tree);
        let had: HashMap<&str, &TextBody> = old.texts.iter().map(|t| (t.0.as_str(), t.1)).collect();
        let texts: Vec<&(String, &TextBody)> = new.texts.iter().filter(|(r, b)| had.get(r.as_str()).is_none_or(|o| o.paragraphs != b.paragraphs)).collect();
        let mut did = false;
        for (rec, _) in &texts {
            if let Some(b) = self.file_text(tree, rec) {
                sh.found(&text_name(tree, rec), &text::rich(b))?;
            }
        }
        for (rec, b) in texts {
            let t = sh.doc.get_text(text_name(tree, rec));
            let there = rich::read(&t, None);
            did |= rich::sync(&sh.doc, &sh.styles, &t, 0, &there, &like(text::rich(b), &there))?;
        }
        let same = new.recs.len() == old.recs.len() && new.recs.iter().zip(&old.recs).all(|(a, b)| a == b);
        if same {
            return Ok(did);
        }
        let state = self.state(sh, tree);
        let m = tree_map(sh, tree);
        let none = Fields::new();
        // a changed table says what is merged in it as it is here now
        let table = |r: &str| r.split_once(':').map(|x| x.0.to_string());
        let tables: HashSet<String> = new.recs.iter().filter(|(r, f, _)| a.get(r.as_str()) != Some(&f)).filter_map(|x| table(&x.0)).chain(old.recs.iter().filter(|x| !new.recs.iter().any(|y| x.0.contains(':') && y.0 == x.0)).filter_map(|x| table(&x.0))).collect();
        for (rec, f, listed) in &new.recs {
            let was = a.get(rec.as_str()).copied();
            if rec.contains(":c:") && table(rec).is_some_and(|t| tables.contains(&t)) {
                for k in ["gridSpan", "rowSpan", "hMerge", "vMerge"] {
                    if let (Some(v), Some(o)) = (f.get(k), state.recs.get(rec).and_then(|s| s.get(k))) {
                        if v != o {
                            put(&m, &format!("{rec}/{k}"), v)?;
                            did = true;
                        }
                    }
                }
            }
            if was == Some(f) {
                continue;
            }
            let s = state.recs.get(rec).unwrap_or(&none);
            if *listed && was.is_none() && !state.is(rec) {
                put(&m, &format!("{rec}/"), &json!(true))?;
                did = true;
            }
            // one that was there: what was changed in it; a new one: all of it, whatever had its name
            for k in f.keys().chain(was.unwrap_or(s).keys().filter(|k| !f.contains_key(*k))) {
                if k == ORDER || was.is_some_and(|w| w.get(k) == f.get(k)) || s.get(k) == f.get(k) {
                    continue;
                }
                put(&m, &format!("{rec}/{k}"), f.get(k).unwrap_or(&Value::Null))?;
                did = true;
            }
        }
        let now: HashSet<&str> = new.recs.iter().map(|r| r.0.as_str()).collect();
        for (rec, _, listed) in &old.recs {
            if *listed && !now.contains(rec.as_str()) && state.there.get(rec) != Some(&false) {
                put(&m, &format!("{rec}/"), &json!(false))?;
                did = true;
            }
        }
        // the order in each group
        let groups = |f: &Flat| {
            let mut g: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for (r, f, _) in f.recs.iter().filter(|r| r.2) {
                g.entry(f.get(IN).and_then(Value::as_str).unwrap_or("").into()).or_default().push(r.clone());
            }
            g
        };
        let was = groups(&old);
        for (g, l) in groups(&new) {
            if was.get(&g) == Some(&l) {
                continue;
            }
            let places: Rows = l.iter().filter_map(|r| Some((r.clone(), [(ORDER.to_string(), state.recs.get(r)?.get(ORDER)?.clone())].into()))).collect();
            for (r, f) in ordered(&places, l.iter().map(|r| (r.clone(), Fields::new())).collect()) {
                if places.get(&r).and_then(|p| p.get(ORDER)) != f.get(ORDER) {
                    put(&m, &format!("{r}/{ORDER}"), &f[ORDER])?;
                    did = true;
                }
            }
        }
        Ok(did)
    }

    // ---- from the room to the model ----------------------------------------------------------------

    fn text_of(&self, sh: &Shared, tree: &str, rec: &str, f: Option<Value>) -> TextBody {
        let name = text_name(tree, rec);
        let file = self.file_text(tree, rec);
        match file {
            Some(b) if !sh.founded(&name) => text_back(f, b.paragraphs.clone()),
            _ => text_back(f, text::paragraphs(&rich::read(&sh.doc.get_text(name), None))),
        }
    }

    /// The shapes of a tree, and the names of what is in them.
    fn shapes(&self, sh: &Shared, tree: &str, s: &State, names: &mut Names) -> Vec<Shape> {
        // what is in a group that is not there (any more) stands by itself, and so does one of
        // two that were put into each other
        let is = |r: &str| s.is(r) && num(r).is_some();
        let up = |r: &str| s.recs.get(r).and_then(|f| f.get(IN)).and_then(Value::as_str).filter(|g| is(g) && s.recs.get(*g).and_then(|f| f.get("kind/type")) == Some(&json!("group"))).map(str::to_string);
        let mut kids: HashMap<String, Vec<String>> = HashMap::new();
        for (_, v) in s.by_group(|r| num(r).is_some()) {
            for r in v {
                let mut g = up(&r);
                // (the round is broken at its smallest)
                let (mut at, mut least, mut n) = (g.clone(), r.clone(), 0);
                while let Some(x) = at {
                    if x == r {
                        if least == r {
                            g = None;
                        }
                        break;
                    }
                    if x < least {
                        least.clone_from(&x);
                    }
                    n += 1;
                    at = if n > 1000 { None } else { up(&x) };
                }
                kids.entry(g.unwrap_or_default()).or_default().push(r);
            }
        }
        let place = |r: &String| s.recs.get(r).and_then(|f| f.get(ORDER)).and_then(Value::as_f64).unwrap_or(0.0);
        kids.values_mut().for_each(|v| v.sort_by(|a, b| place(a).total_cmp(&place(b)).then_with(|| a.cmp(b))));
        let lists = s.by_group(|r| r.contains(':') && num(r).is_none());
        self.shapes_in(sh, tree, s, "", &kids, &lists, names, 0)
    }
    #[allow(clippy::too_many_arguments)]
    fn shapes_in(&self, sh: &Shared, tree: &str, s: &State, group: &str, kids: &HashMap<String, Vec<String>>, lists: &HashMap<String, Vec<String>>, names: &mut Names, depth: usize) -> Vec<Shape> {
        let mut out = Vec::new();
        for rec in kids.get(group).into_iter().flatten() {
            let Some(f) = s.recs.get(rec) else { continue };
            let mut x = shape_back(rec, f.clone());
            if let Some(t) = f.get("text") {
                x.text = Some(self.text_of(sh, tree, rec, Some(t.clone())));
            }
            let mut names_of = |l: String| -> Vec<(String, String)> {
                let v: Vec<(String, String)> = lists.get(&l).into_iter().flatten().filter_map(|r| Some((r.clone(), r.strip_prefix(&l)?.strip_prefix(':')?.to_string()))).collect();
                names.insert(l, v.iter().map(|x| x.1.clone()).collect());
                v
            };
            match &mut x.kind {
                ShapeKind::Table(t) => {
                    let (rows, cols) = (names_of(row_list(rec)), names_of(col_list(rec)));
                    let mut plain_cell = fields(&Cell::new(""));
                    plain_cell.remove("text");
                    t.cols = cols.iter().map(|(r, _)| s.recs.get(r).and_then(|f| f.get("w")).and_then(Value::as_f64).unwrap_or(72.0)).collect();
                    t.rows = rows
                        .iter()
                        .map(|(r, name)| Row {
                            cells: cols
                                .iter()
                                .map(|(_, col)| {
                                    let rec = cell_rec(rec, name, col);
                                    match s.recs.get(&rec) {
                                        Some(f) => {
                                            // (one written in before it was anybody's has not all of them)
                                            let mut f: Fields = plain_cell.iter().map(|(k, v)| (k.clone(), v.clone())).chain(f.clone()).collect();
                                            let text = f.remove("text");
                                            Cell { text: self.text_of(sh, tree, &rec, text), ..lenient(f).unwrap_or_else(|| Cell::new("")) }
                                        }
                                        // one's row and another's column
                                        None => Cell::new(""),
                                    }
                                })
                                .collect(),
                            ..s.recs.get(r).and_then(|f| lenient(f.iter().filter(|x| x.0 != IN && x.0 != ORDER).map(|(k, v)| (k.clone(), v.clone())).collect())).unwrap_or_default()
                        })
                        .collect();
                    let odd = |t: &Table| fitted(t).is_some();
                    if let Some(good) = fitted(t).filter(|_| !matches!(self.file_shape(tree, rec).map(|s| &s.kind), Some(ShapeKind::Table(b)) if odd(b))) {
                        *t = good;
                    }
                }
                ShapeKind::Ink { strokes } => {
                    *strokes = names_of(ink_list(rec)).iter().filter_map(|(r, _)| s.recs.get(r).and_then(|f| lenient(f.iter().filter(|x| x.0 != IN && x.0 != ORDER).map(|(k, v)| (k.clone(), v.clone())).collect()))).collect();
                }
                ShapeKind::Group { children, .. } if depth < 64 => *children = self.shapes_in(sh, tree, s, rec, kids, lists, names, depth + 1),
                _ => {}
            }
            out.push(x);
        }
        out
    }

    fn comments(s: &State, by: &HashMap<String, Vec<String>>, of: &str, names: &mut Names, depth: usize) -> Vec<Comment> {
        let recs = by.get(of).cloned().unwrap_or_default();
        if recs.is_empty() && of != "c" {
            return Vec::new();
        }
        names.insert(of.into(), recs.iter().map(|r| r[1..].to_string()).collect());
        recs.iter()
            .map(|r| {
                let f: Fields = s.recs.get(r).into_iter().flatten().filter(|x| x.0 != IN && x.0 != ORDER).map(|(k, v)| (k.clone(), v.clone())).collect();
                let replies = if depth < 64 { Self::comments(s, by, r, names, depth + 1) } else { Vec::new() };
                Comment { replies, ..lenient(f).unwrap_or_default() }
            })
            .collect()
    }

    fn slide(&mut self, sh: &Shared, id: SlideId) -> Arc<Slide> {
        let t = slide_tree(id);
        let s = self.state(sh, &t);
        let mut names = Names::new();
        let mut own = s.recs.get("").cloned().unwrap_or_default();
        let notes = own.remove("notes");
        let shapes = self.shapes(sh, &t, &s, &mut names);
        let by = s.by_group(|r| r.starts_with(['a', 'c']));
        let anims = by.get("a").cloned().unwrap_or_default();
        names.insert("a".into(), anims.iter().map(|a| a[1..].to_string()).collect());
        let animations = anims.iter().map(|a| lenient(s.recs.get(a).into_iter().flatten().filter(|x| x.0 != IN && x.0 != ORDER).map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default()).collect();
        let comments = Self::comments(&s, &by, "c", &mut names, 0);
        let notes = self.text_of(sh, &t, NOTES, notes);
        self.names.insert(t, names);
        Arc::new(Slide { id, shapes, animations, comments, notes, ..lenient(own).unwrap_or_default() })
    }
    fn layout(&mut self, sh: &Shared, id: LayoutId) -> Layout {
        let t = layout_tree(id);
        let s = self.state(sh, &t);
        let mut names = Names::new();
        let shapes = self.shapes(sh, &t, &s, &mut names);
        self.names.insert(t, names);
        Layout { id, shapes, ..lenient(s.recs.get("").cloned().unwrap_or_default()).unwrap_or_default() }
    }
    /// Without its layouts.
    fn master(&mut self, sh: &Shared, t: &str) -> Master {
        let s = self.state(sh, t);
        let mut names = Names::new();
        let shapes = self.shapes(sh, t, &s, &mut names);
        self.names.insert(t.into(), names);
        let m: Master = lenient(s.recs.get("").cloned().unwrap_or_default()).unwrap_or_default();
        Master { id: num(&t[1..]).map_or(m.id, MasterId), shapes, ..m }
    }

    /// The presentation shown with these trees as the room has them now, and with `top` what there is.
    fn made(&mut self, sh: &Shared, top: bool, touched: &BTreeSet<String>) -> Arc<Presentation> {
        let was = self.shown.clone();
        let state = top.then(|| self.state(sh, ALL));
        let mut p = match &state {
            Some(s) => {
                let own: Presentation = lenient(s.recs.get("").cloned().unwrap_or_default()).unwrap_or_else(|| alone(&was));
                Presentation { next_id: was.next_id, ..own }
            }
            None => (*was).clone(),
        };
        if let Some(s) = &state {
            let by = s.by_group(|_| true);
            let list = |g: &str| by.get(g).cloned().unwrap_or_default();
            // whatever two people did, a presentation has a master with a layout
            (p.slides, p.masters, p.media, p.sections) = Default::default();
            for r in list("d") {
                let (Some(f), Some(id)) = (s.recs.get(&r), num(&r[1..])) else { continue };
                let mut f: Fields = f.iter().filter(|x| x.0 != IN && x.0 != ORDER).map(|(k, v)| (k.clone(), v.clone())).collect();
                let data = f.remove("data");
                let data = self.media_back(MediaId(id), data.as_ref().and_then(Value::as_str).unwrap_or(""));
                p.media.push(MediaItem { id: MediaId(id), data, ..lenient(f).unwrap_or_default() });
            }
            let sections = list("e");
            for e in &sections {
                p.sections.push(Section { name: s.recs.get(e).and_then(|f| f.get("name")).and_then(Value::as_str).unwrap_or("").into(), slides: Vec::new() });
            }
            self.names.insert(ALL.into(), [("e".to_string(), sections.iter().map(|e| e[1..].to_string()).collect())].into());
            for r in list("s") {
                let Some(id) = num(&r[1..]).map(SlideId) else { continue };
                if let Some(i) = s.recs.get(&r).and_then(|f| f.get("in")).and_then(Value::as_str).and_then(|e| sections.iter().position(|x| x == e)) {
                    p.sections[i].slides.push(id);
                }
                let x = match was.slides.iter().find(|x| x.id == id).filter(|_| !touched.contains(&r)) {
                    Some(x) => x.clone(),
                    None => self.slide(sh, id),
                };
                p.slides.push(x);
            }
            for r in list("m") {
                let Some(id) = num(&r[1..]).map(MasterId) else { continue };
                let old = was.masters.iter().find(|x| x.id == id);
                let layouts: Vec<String> = list(&r);
                let still = old.is_some_and(|o| o.layouts.iter().map(|l| layout_tree(l.id)).eq(layouts.iter().cloned())) && !touched.contains(&r) && !layouts.iter().any(|l| touched.contains(l));
                if let (true, Some(o)) = (still, old) {
                    p.masters.push(o.clone());
                    continue;
                }
                let mut m = match old.filter(|_| !touched.contains(&r)) {
                    Some(o) => (**o).clone(),
                    None => self.master(sh, &r),
                };
                m.layouts = layouts
                    .iter()
                    .filter_map(|l| {
                        let id = LayoutId(num(&l[1..])?);
                        Some(match old.and_then(|o| o.layout(id)).filter(|_| !touched.contains(l)) {
                            Some(l) => l.clone(),
                            None => self.layout(sh, id),
                        })
                    })
                    .collect();
                p.masters.push(Arc::new(m));
            }
            for (t, slot, old) in [(NOTES_MASTER, &mut p.notes_master, &was.notes_master), (HANDOUT, &mut p.handout_master, &was.handout_master)] {
                *slot = None;
                if s.is(t) {
                    *slot = Some(match old.as_ref().filter(|_| !touched.contains(t)) {
                        Some(o) => o.clone(),
                        None => Arc::new(self.master(sh, t)),
                    });
                }
            }
        } else {
            for t in touched {
                match t.as_bytes().first() {
                    Some(b's') => {
                        if let Some(i) = num(&t[1..]).and_then(|id| p.slides.iter().position(|s| s.id == SlideId(id))) {
                            p.slides[i] = self.slide(sh, p.slides[i].id);
                        }
                    }
                    Some(b'm') => {
                        if let Some(i) = num(&t[1..]).and_then(|id| p.masters.iter().position(|s| s.id == MasterId(id))) {
                            let m = self.master(sh, t);
                            p.masters[i] = Arc::new(Master { layouts: p.masters[i].layouts.clone(), ..m });
                        }
                    }
                    Some(b'y') => {
                        let Some(id) = num(&t[1..]).map(LayoutId) else { continue };
                        for m in &mut p.masters {
                            if let Some(i) = m.layouts.iter().position(|l| l.id == id) {
                                Arc::make_mut(m).layouts[i] = self.layout(sh, id);
                            }
                        }
                    }
                    Some(b'n') if p.notes_master.is_some() => p.notes_master = Some(Arc::new(self.master(sh, t))),
                    Some(b'h') if p.handout_master.is_some() => p.handout_master = Some(Arc::new(self.master(sh, t))),
                    _ => {}
                }
            }
        }
        Arc::new(p)
    }

    /// The room's changes put into the presentation shown.
    pub fn take(&mut self, sh: &Shared, ch: &Changes) -> Arc<Presentation> {
        let mut touched = BTreeSet::new();
        let mut top = false;
        for c in ch.maps.keys().chain(ch.texts.keys()) {
            let ContainerID::Root { name, .. } = c else { continue };
            let mut p = name.split(':');
            match (p.next(), p.next()) {
                (Some("t"), Some(ALL)) => top = true,
                (Some("t" | "x"), Some(t)) => { touched.insert(t.to_string()); }
                _ => {}
            }
        }
        if top || !touched.is_empty() {
            self.shown = self.made(sh, top, &touched);
        }
        self.shown.clone()
    }

    pub fn shown(&self) -> &Arc<Presentation> {
        &self.shown
    }

    /// Bytes came. The presentation with them, when it waits for them.
    pub fn blob(&mut self, sh: &Shared, h: &str, b: Vec<u8>) -> Option<Arc<Presentation>> {
        if hash(&b) != h {
            return None;
        }
        self.blobs.insert(h.into(), Arc::new(b));
        if !self.wanted.remove(h) {
            return None;
        }
        let s = self.state(sh, ALL);
        let mut p = (*self.shown).clone();
        for m in p.media.iter_mut().filter(|m| m.data.is_empty()) {
            if s.recs.get(&format!("d{}", m.id)).and_then(|f| f.get("data")).and_then(Value::as_str) == Some(h) {
                m.data = self.blobs[h].clone();
            }
        }
        self.shown = Arc::new(p);
        Some(self.shown.clone())
    }
    pub fn have(&self, h: &str) -> Option<Arc<Vec<u8>>> {
        self.blobs.get(h).cloned()
    }

    /// A record's text in the room, when it has one there; and its body in `p`.
    fn text_at(&self, sh: &Shared, tree: &str, rec: &str) -> Option<LoroText> {
        let name = text_name(tree, rec);
        (sh.founded(&name) || self.file_text(tree, rec).is_none()).then(|| sh.doc.get_text(name))
    }

    /// Nothing in `p` the room has not.
    pub fn is(&self, p: &Arc<Presentation>) -> bool {
        Arc::ptr_eq(p, &self.shown) || Presentation { next_id: 0, ..(**p).clone() } == Presentation { next_id: 0, ..(*self.shown).clone() }
    }
}

/// The last paragraph has no end in the room (two people's changes met): what the app shows as one
/// is not one the person put there.
fn like(mut new: Rich, there: &Rich) -> Rich {
    let ended = there.spans.last().is_none_or(|s| s.0.ends_with(PARA));
    if !ended {
        if let Some((s, a)) = new.spans.last_mut() {
            if a.is_empty() && s.ends_with(PARA) {
                s.pop();
                if s.is_empty() {
                    new.spans.pop();
                }
            }
        }
    }
    new
}

/// The presentation as JSON where the same is the same: runs that are one, media by their hash.
pub fn canonical(p: &Presentation) -> Value {
    fn shapes(v: &mut [Shape]) {
        for s in v {
            s.text.iter_mut().for_each(text::normal);
            match &mut s.kind {
                ShapeKind::Table(t) => t.rows.iter_mut().flat_map(|r| &mut r.cells).for_each(|c| text::normal(&mut c.text)),
                ShapeKind::Group { children, .. } => shapes(children),
                _ => {}
            }
        }
    }
    let mut p = p.clone();
    p.next_id = 0;
    let media: Vec<Value> = std::mem::take(&mut p.media).into_iter().map(|m| json!([m.id, m.name, m.content_type, m.link, m.data.len(), hash(&m.data)])).collect();
    for s in &mut p.slides {
        let s = Arc::make_mut(s);
        shapes(&mut s.shapes);
        text::normal(&mut s.notes);
    }
    for m in p.masters.iter_mut().chain(&mut p.notes_master).chain(&mut p.handout_master) {
        let m = Arc::make_mut(m);
        shapes(&mut m.shapes);
        m.layouts.iter_mut().for_each(|l| shapes(&mut l.shapes));
    }
    let order: HashMap<SlideId, usize> = p.slides.iter().enumerate().map(|(i, s)| (s.id, i)).collect();
    for s in &mut p.sections {
        s.slides.retain(|s| order.contains_key(s));
        s.slides.sort_by_key(|s| order[s]);
    }
    let mut v = serde_json::to_value(&p).unwrap_or_default();
    v["media"] = json!(media);
    v
}
