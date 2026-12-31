//! DeckCraft's session and the room's document (`osada_sync::live::Model`).

use std::sync::atomic::Ordering;
use std::sync::Arc;

use base64::Engine as _;
use deckcraft_engine::cmd::file::{open_checked, save_bytes};
use deckcraft_engine::geom::Point;
use deckcraft_engine::model::text::TextBody;
use deckcraft_engine::model::{find_shape, Presentation, id_taken, Shape, ShapeId, ShapeKind, SlideId, ID_BAND};
use deckcraft_engine::{DocState, Selection, Session, Target, TextSel};
use osada_host::Who;
use osada_sync::comments::{Done, Op};
use osada_sync::live::{Model, Other};
use osada_sync::loro::LoroResult;
use osada_sync::shared::{Changes, Delta, Shared};
use serde_json::{json, Value};

use crate::{cell_rec, col_list, layout_tree, master_tree, row_list, slide_tree, text, text_name, Deck, HANDOUT, NOTES, NOTES_MASTER, SHAPE};

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD_NO_PAD;

/// A place in a text: a mark in the room's, or as it is while the room has not got that text.
#[derive(Clone)]
enum At {
    Mark(Vec<u8>),
    Plain(usize),
}

/// The person's selection by what it is of.
pub struct Held {
    tree: String,
    slide: Option<SlideId>,
    slides: Vec<SlideId>,
    text: Option<(TextSel, String, At, At)>,
    cells: Option<(ShapeId, [String; 4])>,
    composing: Option<At>,
}

osada_host::app!(Deck, Session);

/// The tree that is on the canvas.
fn tree(d: &DocState) -> Option<String> {
    Some(match d.selection.target {
        Target::Slides => slide_tree(d.current_slide()?.id),
        Target::Master { master } => master_tree(d.doc.masters.get(master)?.id),
        Target::Layout { master, layout } => layout_tree(d.doc.masters.get(master)?.layouts.get(layout)?.id),
        Target::NotesMaster => NOTES_MASTER.into(),
        Target::Handout => HANDOUT.into(),
    })
}
/// The body a text selection is in.
fn text_body<'a>(d: &'a DocState, t: &TextSel) -> Option<&'a TextBody> {
    if t.notes {
        return d.current_slide().map(|s| &s.notes);
    }
    let s = d.shape(t.shape)?;
    match (t.cell, &s.kind) {
        (Some((r, c)), ShapeKind::Table(x)) => x.rows.get(r)?.cells.get(c).map(|c| &c.text),
        (Some(_), _) => None,
        _ => s.text.as_ref(),
    }
}

impl Deck {
    fn rec_of(&self, tree: &str, t: &TextSel) -> Option<String> {
        if t.notes {
            return Some(NOTES.into());
        }
        let shape = t.shape.to_string();
        let Some((r, c)) = t.cell else { return Some(shape) };
        let n = self.names.get(tree)?;
        Some(cell_rec(&shape, n.get(&row_list(&shape))?.get(r)?, n.get(&col_list(&shape))?.get(c)?))
    }
    /// The text selection a record is, its places left out.
    fn sel_of(&self, tree: &str, rec: &str) -> Option<TextSel> {
        if rec == NOTES {
            return Some(TextSel { notes: true, ..Default::default() });
        }
        let mut p = rec.split(':');
        let shape = p.next()?;
        let mut t = TextSel { shape: ShapeId(shape.parse().ok()?), ..Default::default() };
        if let (Some("c"), Some(r), Some(c)) = (p.next(), p.next(), p.next()) {
            let n = self.names.get(tree)?;
            let at = |l: String, x: &str| n.get(&l)?.iter().position(|y| y == x);
            t.cell = Some((at(row_list(shape), r)?, at(col_list(shape), c)?));
        }
        Some(t)
    }
    fn at(&self, sh: &Shared, tree: &str, rec: &str, b: &TextBody, p: (usize, usize)) -> At {
        let i = text::index(b, p);
        match self.text_at(sh, tree, rec).and_then(|t| sh.mark(&t, i)) {
            Some(m) => At::Mark(m),
            None => At::Plain(i),
        }
    }
    fn back(sh: &Shared, b: &TextBody, a: &At) -> (usize, usize) {
        text::pos(b, match a {
            At::Mark(m) => sh.place(m).map_or(0, |p| p.1),
            At::Plain(i) => *i,
        })
    }

    /// Puts the presentation into the app, the person's selection where it was in it.
    fn show_in(&mut self, sh: &Shared, d: &mut DocState, p: Arc<Presentation>, held: Option<Held>, ch: Option<&Changes>) {
        let next = d.doc.next_id;
        let mut p = p;
        if p.next_id != next {
            Arc::make_mut(&mut p).next_id = next;
        }
        self.shown = p.clone();
        d.doc = p;
        d.revision += 1;
        // what was under way goes on from here: its undo is the room's, not this presentation
        let copy = || Arc::new((*self.shown).clone());
        if let Some(i) = &mut d.interaction {
            i.doc = copy();
        }
        if let Some(c) = &mut d.composition {
            c.before = copy();
        }
        d.last_duplicate = None;
        if let Some(h) = held {
            if let Some(i) = h.slide.and_then(|s| d.doc.slide_index(s)) {
                d.selection.slide = i;
            }
            d.selection.slides = h.slides.into_iter().filter(|s| d.doc.slide_index(*s).is_some()).collect();
            let place = |t: &str| {
                d.doc.masters.iter().enumerate().find_map(|(i, m)| {
                    if master_tree(m.id) == t {
                        return Some(Target::Master { master: i });
                    }
                    m.layouts.iter().position(|l| layout_tree(l.id) == t).map(|l| Target::Layout { master: i, layout: l })
                })
            };
            if matches!(d.selection.target, Target::Master { .. } | Target::Layout { .. }) {
                d.selection.target = place(&h.tree).unwrap_or_default();
            }
            d.selection.text = h.text.and_then(|(was, rec, anchor, caret)| {
                let t = self.sel_of(&h.tree, &rec)?;
                let mut t = TextSel { shape: was.shape, ..t };
                let b = text_body(d, &t)?;
                t.caret = Self::back(sh, b, &caret);
                t.anchor = Self::back(sh, b, &anchor);
                t.line_end = was.line_end.filter(|l| *l == was.caret).map(|_| t.caret);
                if let (Some(a), Some(b)) = (&h.composing, text_body(d, &t)) {
                    let at = Self::back(sh, b, a);
                    if let Some(c) = &mut d.composition {
                        c.start = at;
                    }
                }
                Some(t)
            });
            if d.selection.text.is_none() {
                d.composition = None;
            }
            d.selection.cells = h.cells.and_then(|(id, n)| {
                let (names, s) = (self.names.get(&h.tree)?, id.to_string());
                let at = |l: String, x: &str| names.get(&l)?.iter().position(|y| y == x);
                Some((id, (at(row_list(&s), &n[0])?, at(col_list(&s), &n[1])?), (at(row_list(&s), &n[2])?, at(col_list(&s), &n[3])?)))
            });
        } else if let (Some(ch), Some(t)) = (ch, d.selection.text.clone()) {
            // after an undo: where that changed something
            let at = tree(d).and_then(|tree| {
                let rec = self.rec_of(&tree, &t)?;
                let name = text_name(&tree, &rec);
                let (c, delta) = ch.texts.iter().next()?;
                let osada_sync::loro::ContainerID::Root { name: n, .. } = c else { return None };
                if n.as_str() != name {
                    return None;
                }
                let (mut at, mut last) = (0, 0);
                for x in delta {
                    match *x {
                        Delta::Keep(n) => at += n,
                        Delta::Put(n) | Delta::Restyle(n) => {
                            at += n;
                            last = at;
                        }
                        Delta::Take(_) => last = at,
                    }
                }
                Some(text::pos(text_body(d, &t)?, last))
            });
            let fit = |b: Option<&TextBody>, p: (usize, usize)| b.map_or((0, 0), |b| text::pos(b, text::index(b, p)));
            let (a, c) = match at {
                Some(p) => (p, p),
                None => (fit(text_body(d, &t), t.anchor), fit(text_body(d, &t), t.caret)),
            };
            d.selection.text = Some(TextSel { anchor: a, caret: c, line_end: None, ..t });
        }
        clamp(d);
    }

    fn hold(&self, sh: &Shared, d: &DocState) -> Option<Held> {
        let tree = tree(d).unwrap_or_default();
        let s = &d.selection;
        let text = s.text.as_ref().and_then(|t| {
            let (rec, b) = (self.rec_of(&tree, t)?, text_body(d, t)?);
            let (a, c) = (self.at(sh, &tree, &rec, b, t.anchor), self.at(sh, &tree, &rec, b, t.caret));
            Some((t.clone(), rec, a, c))
        });
        let composing = d.composition.as_ref().and_then(|c| {
            let (t, rec, ..) = text.as_ref()?;
            Some(self.at(sh, &tree, rec, text_body(d, t)?, c.start))
        });
        let cells = s.cells.and_then(|(id, a, b)| {
            let (n, x) = (self.names.get(&tree)?, id.to_string());
            let (r, c) = (n.get(&row_list(&x))?, n.get(&col_list(&x))?);
            Some((id, [r.get(a.0)?.clone(), c.get(a.1)?.clone(), r.get(b.0)?.clone(), c.get(b.1)?.clone()]))
        });
        Some(Held { slide: d.current_slide().map(|s| s.id), slides: s.slides.clone(), tree, text, cells, composing })
    }
}

/// The selection is of what there is (the engine's own does the same after its commands).
fn clamp(d: &mut DocState) {
    d.selection.slide = d.selection.slide.min(d.doc.slides.len().saturating_sub(1));
    let here = |t: &Target| match *t {
        Target::Master { master } => d.doc.masters.get(master).is_some(),
        Target::Layout { master, layout } => d.doc.masters.get(master).is_some_and(|m| layout < m.layouts.len()),
        Target::Handout => d.doc.handout_master.is_some(),
        Target::NotesMaster => d.doc.notes_master.is_some(),
        Target::Slides => true,
    };
    if !here(&d.selection.target) {
        d.selection.target = Target::Slides;
    }
    let shapes: Vec<ShapeId> = d.selection.shapes.iter().copied().filter(|s| d.shape(*s).is_some()).collect();
    d.selection.shapes = shapes;
    let slides: Vec<SlideId> = d.selection.slides.iter().copied().filter(|s| d.doc.slide(*s).is_some()).collect();
    d.selection.slides = slides;
    if d.selection.text.as_ref().is_some_and(|t| if t.notes { d.current_slide().is_none() } else { d.shape(t.shape).is_none() }) {
        d.selection.text = None;
    }
    if d.selection.cells.is_some_and(|c| d.shape(c.0).is_none()) {
        d.selection.cells = None;
    }
}

/// The others' carets and what they have selected, over the slide. `screen`: where a point of the
/// slide is.
pub fn others(p: &egui::Painter, d: &DocState, screen: impl Fn(Point) -> egui::Pos2) {
    HOST.with(|h| {
        let mut h = h.borrow_mut();
        if !h.front(d.uid) {
            return;
        }
        let Some(here) = tree(d) else { return };
        let Some((w, sh)) = h.model_mut() else { return };
        for o in w.others.all.clone() {
            if o.at["t"].as_str() != Some(&here) {
                continue;
            }
            let named = w.others.named(p.ctx(), &o);
            let ids: Vec<ShapeId> = o.at["h"].as_array().into_iter().flatten().filter_map(|v| Some(ShapeId(u32::try_from(v.as_u64()?).ok()?))).collect();
            let shapes: Vec<&Shape> = ids.iter().filter_map(|i| find_shape(d.shapes(), *i)).collect();
            for (n, s) in shapes.iter().enumerate() {
                let x = deckcraft_engine::cmd::xfrm_of(&d.doc, &d.selection, s);
                let a = x.affine();
                let q = [(0.0, 0.0), (x.w, 0.0), (x.w, x.h), (0.0, x.h)].map(|(u, v)| screen(a * Point::new(u, v)));
                p.add(egui::Shape::closed_line(q.to_vec(), egui::Stroke::new(1.5, osada_host::colour(o.slot))));
                if n == 0 && o.at["x"].is_null() {
                    Who::flag(p, q[0], o.slot, named.then_some(&o.user));
                }
            }
            let Some(rec) = o.at["x"].as_str() else { continue };
            let Some(mut t) = w.sel_of(&here, rec).filter(|t| !t.notes) else { continue };
            let Some(b) = text_body(d, &t) else { continue };
            let at = |k: &str| match &o.at[k] {
                Value::String(s) => B64.decode(s).ok().map(At::Mark),
                v => v.as_u64().map(|n| At::Plain(n as usize)),
            };
            let Some(f) = at("f") else { continue };
            t.caret = Deck::back(sh, b, &f);
            t.anchor = at("a").map_or(t.caret, |a| Deck::back(sh, b, &a));
            if t.is_range() {
                if let Some((l, m)) = deckcraft_engine::cmd::text::text_frame(d, &t) {
                    let (a, b) = t.ordered();
                    for r in l.selection_rects(deckcraft_text::Pos { para: a.0, ch: a.1 }, deckcraft_text::Pos { para: b.0, ch: b.1 }) {
                        let q = [(r.x0, r.y0), (r.x1, r.y0), (r.x1, r.y1), (r.x0, r.y1)].map(|(x, y)| screen(m * Point::new(x, y)));
                        p.add(egui::Shape::convex_polygon(q.to_vec(), osada_host::colour(o.slot).gamma_multiply(0.25), egui::Stroke::NONE));
                    }
                }
            }
            if let Some((top, bottom)) = deckcraft_engine::cmd::text::caret_line(d, &t) {
                Who::caret(p, screen(top), screen(bottom), o.slot, named.then_some(&o.user));
            }
        }
    });
}

fn blank(d: &DocState) -> bool {
    d.path.is_none() && !d.is_dirty() && d.history.undo.is_empty()
}

impl Model for Deck {
    type App = Session;
    type Held = Option<Held>;
    const NAME: &'static str = "deck";
    const SHAPE: u32 = SHAPE;

    fn fresh(app: &Session) -> Session {
        let mut s = Session::new();
        s.prefs.author.clone_from(&app.prefs.author);
        s
    }
    fn rev(app: &Session) -> u64 {
        use std::hash::{Hash, Hasher};
        let Some(d) = app.active() else { return 0 };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (Arc::as_ptr(&d.doc) as usize, d.revision, d.selection.slide, &d.selection.shapes, d.selection.text.as_ref().map(|t| (t.shape, t.anchor, t.caret, t.cell, t.notes))).hash(&mut h);
        h.finish()
    }
    fn which(app: &Session) -> u64 {
        app.active().map_or(0, |d| d.uid)
    }
    fn has(app: &Session, n: u64) -> bool {
        app.documents().iter().any(|d| d.uid == n)
    }
    fn saved(app: &mut Session) {
        if let Some(d) = app.active_mut() {
            d.saved_doc = d.doc.clone();
        }
    }
    fn dirty(app: &Session) -> bool {
        app.active().is_some_and(DocState::is_dirty)
    }
    fn named(app: &mut Session, name: &str) {
        if let Some(d) = app.active_mut().filter(|d| d.path.as_deref() != Some(name)) {
            d.path = Some(name.into());
        }
    }
    fn lost(app: &mut Session) {
        if let Some(d) = app.active_mut() {
            (d.path, d.saved_doc) = (None, std::sync::Arc::new((*d.doc).clone()));
        }
    }
    fn author(app: &mut Session, name: &str) {
        app.prefs.author = name.into();
    }
    fn allow(may: bool) {
        deckcraft_engine::LOOKING.store(!may, Ordering::Relaxed);
    }
    fn open(app: &mut Session, name: &str, file: &[u8]) -> Result<(), String> {
        // everybody has the same ids for what is in the file, whatever they are to make
        let band = ID_BAND.swap(0, Ordering::Relaxed);
        let p = open_checked(name, file);
        ID_BAND.store(band, Ordering::Relaxed);
        let (p, lost) = p.map_err(|e| e.to_string())?;
        // it saves by itself: what could not be read would be gone from the file
        if !lost.is_empty() {
            let what: Vec<_> = lost.slides.iter().chain(&lost.media).chain(&lost.warnings).take(3).map(String::as_str).collect();
            return Err(format!("not all of it can be read here, and saving would lose that: {}", what.join(", ")));
        }
        deckcraft_engine::fonts::install_embedded_fonts(&p);
        // another version of the document that is open: in its place
        if let Some(old) = app.active_mut().filter(|o| o.path.as_deref() == Some(name)) {
            let mut d = DocState::new(p, Some(name.into()), name.into());
            d.uid = old.uid;
            *old = d;
            return Ok(());
        }
        if app.documents().len() == 1 && app.active().is_some_and(blank) {
            app.close_document(0);
        }
        deckcraft_engine::cmd::file::add_opened(app, name, Some(name.into()), p);
        Ok(())
    }
    fn save(app: &mut Session, name: &str) -> Result<Vec<u8>, String> {
        let d = app.active().ok_or("no presentation is open")?;
        save_bytes(&d.doc, name.rsplit('.').next().unwrap_or("pptx").to_ascii_lowercase().as_str()).map_err(|e| e.to_string())
    }
    fn begin(sh: &Shared, _: &mut Session) {
        // a presentation nobody shares has band 0: the app's own way with ids
        ID_BAND.store(if sh.slot == 0 { 0 } else { (sh.slot % 2046 + 1) << 20 }, Ordering::Relaxed);
    }

    fn align(was: &Session, app: &mut Session) {
        let (Some(o), Some(d)) = (was.active(), app.active_mut()) else { return };
        if let Some(p) = crate::align(&o.doc, &d.doc) {
            d.doc = Arc::new(p);
            d.selection = Selection { slide: d.selection.slide, ..Default::default() };
            d.revision += 1;
            clamp(d);
        }
    }
    fn twin(app: &Session) -> Option<Session> {
        let d = app.active()?;
        let mut s = Self::fresh(app);
        s.add_document(DocState::new((*d.doc).clone(), d.path.clone(), d.title.clone()));
        Some(s)
    }
    fn seed(sh: &Shared, app: &Session) -> LoroResult<Deck> {
        Deck::seed(sh, &app.active().map(|d| d.doc.clone()).unwrap_or_default())
    }
    fn attach(sh: &Shared, app: &mut Session) -> Deck {
        let Some(d) = app.active_mut() else { return Deck::attach(sh, &Default::default()) };
        let mut g = Deck::attach(sh, &d.doc);
        // ids this one has made in the room before
        let band = ID_BAND.load(Ordering::Relaxed);
        if band > 0 {
            id_taken(g.last_id(sh, band).max(band));
        }
        let p = g.shown.clone();
        g.show_in(sh, d, p, None, None);
        d.selection.text = None;
        d.saved_doc = d.doc.clone();
        g
    }
    fn out(&mut self, sh: &Shared, app: &Session) -> LoroResult<bool> {
        match app.active() {
            Some(d) => Deck::out(self, sh, &d.doc),
            None => Ok(false),
        }
    }
    fn same(&self, app: &Session) -> bool {
        app.active().is_none_or(|d| self.is(&d.doc))
    }
    fn take(&mut self, sh: &Shared, ch: &Changes, app: &mut Session, held: Option<Option<Held>>) {
        let p = Deck::take(self, sh, ch);
        if let Some(d) = app.active_mut() {
            self.show_in(sh, d, p, held.flatten(), Some(ch));
        }
    }

    fn comments(app: &mut Session, ops: &[Op]) -> Vec<Done> {
        let Some(d) = app.active_mut() else { return Vec::new() };
        let done = crate::comments::take(Arc::make_mut(&mut d.doc), ops);
        d.revision += 1;
        done
    }

    fn mark(app: &Session) -> u64 {
        app.active().map_or(0, |d| {
            // a drag or a word being composed is a step of its own, which the app counts at its end
            let on = d.interaction.as_ref().is_some_and(|i| !Arc::ptr_eq(&i.doc, &d.doc)) || d.composition.as_ref().is_some_and(|c| !Arc::ptr_eq(&c.before, &d.doc));
            d.history.undo.len() as u64 + d.history.evicted + u64::from(on)
        })
    }
    fn steps(_: &mut Session) -> Vec<(bool, u64)> {
        deckcraft_engine::take_steps()
    }

    fn hold(&self, sh: &Shared, app: &Session) -> Option<Held> {
        app.active().and_then(|d| Deck::hold(self, sh, d))
    }
    fn place(&self, sh: &Shared, app: &Session) -> Value {
        let Some((d, h)) = app.active().and_then(|d| Some((d, Deck::hold(self, sh, d)?))) else { return Value::Null };
        let mut v = json!({ "t": h.tree, "h": d.selection.shapes.iter().take(20).map(|s| s.0).collect::<Vec<_>>() });
        if let Some((_, rec, a, f)) = h.text {
            let at = |a: At| match a {
                At::Mark(m) => json!(B64.encode(m)),
                At::Plain(i) => json!(i),
            };
            (v["x"], v["a"], v["f"]) = (json!(rec), at(a), at(f));
        }
        v
    }
    fn show(&mut self, _: &Shared, _: &mut Session, others: &[Other]) {
        self.others.all = others.to_vec();
    }

    fn uploads(&mut self) -> Vec<(String, Arc<Vec<u8>>)> {
        std::mem::take(&mut self.uploads)
    }
    fn bytes(&self, hash: &str) -> Option<Arc<Vec<u8>>> {
        self.have(hash)
    }
    fn wanted(&self) -> Vec<String> {
        self.wanted.iter().cloned().collect()
    }
    fn blob(&mut self, sh: &Shared, hash: &str, bytes: Vec<u8>, app: &mut Session) -> bool {
        let Some(p) = Deck::blob(self, sh, hash, bytes) else { return false };
        if let Some(d) = app.active_mut() {
            let held = Deck::hold(self, sh, d);
            self.show_in(sh, d, p, held, None);
        }
        true
    }
}
