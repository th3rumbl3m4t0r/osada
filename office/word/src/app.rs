//! WordCraft's session and the room's document (`osada_sync::live::Model`).

use std::sync::atomic::Ordering;
use std::sync::Arc;

use base64::Engine as _;
use osada_host::Who;
use osada_sync::comments::{Done, Op};
use osada_sync::live::{Model, Other};
use osada_sync::loro::{ContainerID, LoroResult};
use osada_sync::shared::{Changes, Delta, Shared};
use serde_json::{json, Value};
use wordcraft_doc::{Pos, ID_BAND};
use wordcraft_engine::{Selection, Session};
use wordcraft_layout::DocLayout;

use crate::{Word, SHAPE};

/// The person's selection as marks in the shared text, which stay where they are in it.
pub struct Held {
    anchor: Option<Vec<u8>>,
    focus: Option<Vec<u8>>,
}

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD_NO_PAD;

impl Word {
    fn mark(&self, sh: &Shared, p: &Pos) -> Option<Vec<u8>> {
        let (t, at) = self.locate(p)?;
        sh.mark(&t, at)
    }
    fn unmark(&self, sh: &Shared, s: &Session, m: &Option<Vec<u8>>) -> Option<Pos> {
        let (c, at) = sh.place(m.as_ref()?)?;
        Some(s.doc.clamp(&self.pos(&c, at)?))
    }
    /// Where the last of these changes is: what an undo goes to.
    fn changed_at(&self, ch: &Changes) -> Option<Pos> {
        let (c, d): (&ContainerID, &Vec<Delta>) = ch.texts.iter().next()?;
        let (mut at, mut last) = (0, 0);
        for x in d {
            match *x {
                Delta::Keep(n) => at += n,
                Delta::Put(n) | Delta::Restyle(n) => {
                    at += n;
                    last = at;
                }
                Delta::Take(_) => last = at,
            }
        }
        self.pos(c, last)
    }
}

osada_host::app!(Word, Session);

/// The others' carets and what they have selected, over the pages. `page`: where a page is on the
/// screen, and its scale.
pub fn others(p: &egui::Painter, clip: egui::Rect, layout: &DocLayout, s: &Session, page: impl Fn(usize) -> Option<(egui::Pos2, f32)>) {
    HOST.with(|h| {
        let mut h = h.borrow_mut();
        if !h.front(s.document_id()) {
            return;
        }
        let Some((w, sh)) = h.model_mut() else { return };
        let p = p.with_clip_rect(clip);
        for o in w.others.all.clone() {
            let at = |k: &str| {
                let m = B64.decode(o.at[k].as_str()?).ok();
                w.unmark(sh, s, &m)
            };
            let Some(f) = at("f") else { continue };
            let a = at("a").unwrap_or_else(|| f.clone());
            if a != f {
                let (a, b) = if a > f { (&f, &a) } else { (&a, &f) };
                for (n, r) in layout.selection_rects(&s.doc, a, b, s.page_hint) {
                    if let Some((at, k)) = page(n) {
                        Who::area(&p, egui::Rect::from_min_size(at + egui::vec2(r.x, r.y) * k, egui::vec2(r.w, r.h) * k), o.slot);
                    }
                }
            }
            let named = w.others.named(p.ctx(), &o);
            let Some(c) = layout.caret_on(&f, s.page_hint) else { continue };
            if let Some((at, k)) = page(c.page) {
                let top = at + egui::vec2(c.x, c.top) * k;
                Who::caret(&p, top, top + egui::vec2(c.width, if c.width > 0.0 { 0.0 } else { c.height }) * k, o.slot, named.then_some(&o.user));
            }
        }
    });
}

impl Model for Word {
    type App = Session;
    type Held = Held;
    const NAME: &'static str = "word";
    const SHAPE: u32 = SHAPE;

    fn fresh(app: &Session) -> Session {
        let mut s = Session::new(wordcraft_doc::Document::new());
        s.author.clone_from(&app.author);
        s
    }
    fn rev(app: &Session) -> u64 {
        app.rev()
    }
    fn which(app: &Session) -> u64 {
        // (all closed: the start screen, over an empty document)
        if app.documents().is_empty() { 0 } else { app.document_id() }
    }
    fn has(app: &Session, n: u64) -> bool {
        app.documents().iter().any(|d| d.id == n)
    }
    fn saved(app: &mut Session) {
        app.dirty = false;
    }
    fn dirty(app: &Session) -> bool {
        app.dirty
    }
    fn named(app: &mut Session, name: &str) {
        if app.path.as_deref() != Some(name.as_ref()) {
            app.path = Some(name.into());
            app.disk_stamp = None;
        }
    }
    fn lost(app: &mut Session) {
        (app.path, app.disk_stamp, app.dirty) = (None, None, true);
    }
    fn author(app: &mut Session, name: &str) {
        app.author = name.into();
    }
    fn allow(may: bool) {
        wordcraft_engine::LOOKING.store(!may, Ordering::Relaxed);
    }
    fn open(app: &mut Session, name: &str, file: &[u8]) -> Result<(), String> {
        let doc = wordcraft_engine::io::open_bytes(name, file)?;
        app.set_document(doc);
        app.dirty = false;
        Ok(())
    }
    fn save(app: &mut Session, name: &str) -> Result<Vec<u8>, String> {
        // who and when is the file's: were it the document's too, each save would be a change to save
        let core = app.doc.core.clone();
        app.stamp_save();
        let b = wordcraft_engine::io::save_bytes(name, &app.doc);
        app.doc.core = core;
        b
    }
    fn begin(sh: &Shared, _: &mut Session) {
        // a document nobody shares has band 0: the app's own way with ids
        ID_BAND.store(if sh.slot == 0 { 0 } else { (sh.slot % 2046 + 1) << 20 }, Ordering::Relaxed);
    }

    fn seed(sh: &Shared, app: &Session) -> LoroResult<Word> {
        Word::seed(sh, &app.doc)
    }
    fn attach(sh: &Shared, app: &mut Session) -> Word {
        let w = Word::attach(sh, &mut app.doc);
        app.sel = Selection::caret(app.doc.clamp(&app.sel.focus));
        app.note_body_replaced();
        app.touch();
        app.dirty = false;
        w
    }
    fn out(&mut self, sh: &Shared, app: &Session) -> LoroResult<bool> {
        Word::out(self, sh, &app.doc)
    }
    fn same(&self, app: &Session) -> bool {
        self.is(&app.doc)
    }
    fn take(&mut self, sh: &Shared, ch: &Changes, app: &mut Session, held: Option<Held>) {
        Word::take(self, sh, ch, &mut app.doc);
        app.sel = match held {
            Some(h) => {
                let focus = self.unmark(sh, app, &h.focus).unwrap_or_else(|| app.doc.clamp(&app.sel.focus));
                let anchor = self.unmark(sh, app, &h.anchor).unwrap_or_else(|| focus.clone());
                Selection { anchor, focus }
            }
            None => Selection::caret(app.doc.clamp(&self.changed_at(ch).unwrap_or_else(|| app.sel.focus.clone()))),
        };
        // what points into the document by place
        app.column = None;
        app.also_selected.clear();
        app.math = None;
        app.note_body_replaced();
        app.touch();
    }

    fn comments(app: &mut Session, ops: &[Op]) -> Vec<Done> {
        crate::comments::take(app, ops)
    }

    fn twice(&self) -> bool {
        !self.twice.is_empty()
    }

    fn mark(app: &Session) -> u64 {
        app.undo_mark()
    }
    fn steps(_: &mut Session) -> Vec<(bool, u64)> {
        wordcraft_engine::take_steps()
    }

    fn hold(&self, sh: &Shared, app: &Session) -> Held {
        Held { anchor: self.mark(sh, &app.sel.anchor), focus: self.mark(sh, &app.sel.focus) }
    }
    fn place(&self, sh: &Shared, app: &Session) -> Value {
        let m = |p: &Pos| self.mark(sh, p).map(|b| B64.encode(b));
        json!({ "a": m(&app.sel.anchor), "f": m(&app.sel.focus) })
    }
    fn show(&mut self, sh: &Shared, app: &mut Session, others: &[Other]) {
        let _ = (sh, app);
        self.others.all = others.to_vec();
    }

    fn uploads(&mut self) -> Vec<(String, Arc<Vec<u8>>)> {
        std::mem::take(&mut self.uploads)
    }
    fn bytes(&self, hash: &str) -> Option<Arc<Vec<u8>>> {
        self.blobs.get(hash).cloned()
    }
    fn wanted(&self) -> Vec<String> {
        self.wanted.iter().cloned().collect()
    }
    fn blob(&mut self, _: &Shared, hash: &str, bytes: Vec<u8>, app: &mut Session) -> bool {
        let shown = Word::blob(self, hash, bytes, &mut app.doc);
        if shown {
            app.touch();
        }
        shown
    }
}
