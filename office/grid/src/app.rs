//! GridCraft's session and the room's document (`osada_sync::live::Model`).

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::atomic::Ordering;
use std::sync::Arc;

use gridcraft_engine::core::{CellRef, RangeRef};
use gridcraft_engine::model::{Workbook, ID_BAND};
use gridcraft_engine::{io, DocState, Selection, Session, Trust};
use osada_host::Who;
use osada_sync::comments::{Done, Op};
use osada_sync::live::{Model, Other};
use osada_sync::loro::LoroResult;
use osada_sync::shared::{Changes, Shared};
use serde_json::{json, Value};

use crate::refs::{cell_key, cell_near, range_at, range_key};
use crate::{own, Grid, Recalc, Two, SHAPE};

/// The person's selection by the lines it is in.
pub struct Held {
    sheet: String,
    active: String,
    anchor: String,
    ranges: Vec<String>,
}

osada_host::app!(Grid, Session);

/// A sheet's lines before and after others' changes, by the sheet's id in the app.
type Moved = HashMap<u64, (Two, Two)>;
thread_local! {
    static MOVED: std::cell::RefCell<Moved> = std::cell::RefCell::default();
}

/// The cell being typed in goes with its row and column; once in each frame, after `frame`.
pub fn follow(draft: Option<(u64, &mut CellRef)>) {
    let moved = MOVED.with(|m| std::mem::take(&mut *m.borrow_mut()));
    let Some((sheet, cell)) = draft else { return };
    if let Some(c) = moved.get(&sheet).and_then(|(was, now)| cell_near(&cell_key(*cell, was), now)) {
        *cell = c;
    }
}

/// The others' cells and what they have selected, over one pane of the grid. `rect`: where a range
/// is on the screen, when the pane shows some of it.
pub fn others(p: &egui::Painter, doc: u64, sheet: u64, rect: impl Fn(RangeRef) -> Option<egui::Rect>) {
    HOST.with(|h| {
        let mut h = h.borrow_mut();
        if !h.front(doc) {
            return;
        }
        let Some((g, _)) = h.model_mut() else { return };
        let Some(key) = g.uids.iter().find(|(_, u)| u.get() == sheet).map(|x| x.0.clone()) else { return };
        let two = g.axes_of(&key);
        for o in g.others.all.clone() {
            if o.at["s"].as_str() != Some(&key) {
                continue;
            }
            let named = g.others.named(p.ctx(), &o);
            for r in o.at["r"].as_array().into_iter().flatten().filter_map(|r| range_at(r.as_str()?, &two)) {
                if let Some(r) = rect(r).filter(|_| !r.is_single()) {
                    Who::area(p, r, o.slot);
                }
            }
            let Some(c) = o.at["c"].as_str().and_then(|c| cell_near(c, &two)) else { continue };
            if let Some(r) = rect(RangeRef::cell(c)) {
                p.rect_stroke(r, 0.0, egui::Stroke::new(2.0, osada_host::colour(o.slot)), egui::StrokeKind::Inside);
                Who::flag(p, r.left_top(), o.slot, named.then_some(&o.user));
            }
        }
    });
}

impl Grid {
    /// Puts the workbook into the app, calculated, each person's view of it as it was.
    fn show_in(&mut self, d: &mut DocState, mut wb: Workbook, calc: Recalc) {
        let mine: HashMap<u64, usize> = d.wb.sheets.iter().enumerate().map(|(i, s)| (s.uid.get(), i)).collect();
        for s in &mut wb.sheets {
            let Some(m) = mine.get(&s.uid.get()).and_then(|i| d.wb.sheets.get(*i)) else { continue };
            if (m.zoom, m.view, m.view_active, m.view_top_left, m.show_formulas) != (s.zoom, s.view, s.view_active, s.view_top_left, s.show_formulas) {
                own(m, Arc::make_mut(s));
            }
        }
        // where each sheet was, for what is kept by place
        let was: Vec<Option<usize>> = wb.sheets.iter().map(|s| mine.get(&s.uid.get()).copied()).collect();
        let front = d.wb.active_sheet();
        let at = was.iter().position(|i| *i == Some(front));
        wb.set_active_sheet(at.unwrap_or_else(|| front.min(wb.sheets.len().saturating_sub(1))));
        if !d.sheet_selections.is_empty() {
            d.sheet_selections = was.iter().map(|i| i.and_then(|i| d.sheet_selections.get(i).cloned()).unwrap_or_default()).collect();
        }
        if at.is_none() {
            d.selection = Selection::default();
        }
        // the app's graph of what depends on what is of the workbook it had
        let other = !Arc::ptr_eq(&d.wb, &self.shown);
        match calc {
            Recalc::All => d.calc.recalc_all(&mut wb),
            Recalc::Cells(c) => {
                if other {
                    d.calc.rebuild(&wb);
                }
                if !c.is_empty() {
                    d.calc.cells_changed(&mut wb, &c);
                }
            }
        }
        // scripts somebody put in are not this person's
        if gridcraft_engine::cmd::extra::has_scripts(&wb) && !gridcraft_engine::cmd::extra::has_scripts(&d.wb) {
            d.scripts_trusted = false;
        }
        d.wb = Arc::new(wb);
        d.revision += 1;
        self.shown = d.wb.clone();
    }

    fn hold(&self, d: &DocState) -> Option<Held> {
        let sheet = self.keys.get(d.wb.active_sheet())?.clone();
        let two = self.axes_of(&sheet);
        let s = &d.selection;
        Some(Held { active: cell_key(s.active, &two), anchor: cell_key(s.anchor, &two), ranges: s.ranges.iter().map(|r| range_key(*r, &two)).collect(), sheet })
    }
}

fn blank(d: &DocState) -> bool {
    d.path.is_none() && !d.is_dirty() && d.undo.is_empty() && d.wb.sheets.iter().all(|s| s.cells.is_empty())
}

impl Model for Grid {
    type App = Session;
    type Held = Option<Held>;
    const NAME: &'static str = "grid";
    const SHAPE: u32 = SHAPE;

    fn fresh(app: &Session) -> Session {
        let mut s = Session::new();
        s.prefs.user_name.clone_from(&app.prefs.user_name);
        s
    }
    fn rev(app: &Session) -> u64 {
        let Some(d) = app.active() else { return 0 };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (Arc::as_ptr(&d.wb) as usize, d.revision, d.wb.active_sheet(), d.selection.active, d.selection.anchor, &d.selection.ranges).hash(&mut h);
        h.finish()
    }
    fn which(app: &Session) -> u64 {
        app.active().map_or(0, |d| d.uid)
    }
    fn has(app: &Session, n: u64) -> bool {
        app.document_index(n).is_some()
    }
    fn saved(app: &mut Session) {
        if let Some(d) = app.active_mut() {
            d.saved = d.wb.clone();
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
            (d.path, d.saved) = (None, Arc::new((*d.wb).clone()));
        }
    }
    fn author(app: &mut Session, name: &str) {
        app.prefs.user_name = name.into();
    }
    fn allow(may: bool) {
        gridcraft_engine::LOOKING.store(!may, Ordering::Relaxed);
    }
    fn open(app: &mut Session, name: &str, file: &[u8]) -> Result<(), String> {
        let (wb, _) = io::open_bytes(name, file).map_err(|e| e.to_string())?;
        if wb.write_reservation.as_ref().is_some_and(|r| r.password.is_some()) {
            return Err(format!("{name} {}", io::MODIFY_PASSWORD_REQUIRED));
        }
        let mut d = DocState::new(wb, Some(name.into()), name.into(), Trust::FromFile);
        // another version of the document that is open: in its place
        if let Some(old) = app.active_mut().filter(|o| o.path.as_deref() == Some(name)) {
            d.uid = old.uid;
            *old = d;
            return Ok(());
        }
        if app.documents().len() == 1 && app.active().is_some_and(blank) {
            app.close_document(0);
        }
        app.add_document(d);
        Ok(())
    }
    fn save(app: &mut Session, name: &str) -> Result<Vec<u8>, String> {
        let d = app.active().ok_or("no workbook is open")?;
        io::save_bytes(&d.wb, name).map_err(|e| e.to_string())
    }
    fn align(was: &Session, app: &mut Session) {
        let (Some(o), Some(d)) = (was.active(), app.active_mut()) else { return };
        crate::align(&o.wb, Arc::make_mut(&mut d.wb));
    }
    fn begin(sh: &Shared, _: &mut Session) {
        // a workbook nobody shares has band 0: the app's own way with ids
        ID_BAND.store(if sh.slot == 0 { 0 } else { (sh.slot % 2046 + 1) << 20 }, Ordering::Relaxed);
    }

    fn seed(sh: &Shared, app: &Session) -> LoroResult<Grid> {
        let wb = app.active().map(|d| d.wb.clone()).unwrap_or_default();
        Grid::seed(sh, &wb)
    }
    fn attach(sh: &Shared, app: &mut Session) -> Grid {
        if app.active().is_none() {
            app.new_workbook();
        }
        let Some(d) = app.active_mut() else { return Grid::attach(sh, &Default::default()) };
        let mut g = Grid::attach(sh, &d.wb);
        let wb = (*g.shown).clone();
        g.show_in(d, wb, Recalc::All);
        d.selection = Selection::at(d.selection.active);
        d.saved = d.wb.clone();
        g
    }
    fn out(&mut self, sh: &Shared, app: &Session) -> LoroResult<bool> {
        match app.active() {
            Some(d) => Grid::out(self, sh, &d.wb),
            None => Ok(false),
        }
    }
    fn besides(&self, sh: &Shared) -> LoroResult<bool> {
        Grid::besides(self, sh)
    }
    fn same(&self, app: &Session) -> bool {
        app.active().is_none_or(|d| self.is(&d.wb))
    }
    fn take(&mut self, sh: &Shared, ch: &Changes, app: &mut Session, held: Option<Option<Held>>) {
        let was = self.axes.clone();
        let (wb, calc) = Grid::take(self, sh, ch);
        let moved = matches!(calc, Recalc::All) && self.axes != was;
        let doc = {
            let Some(d) = app.active_mut() else { return };
            self.show_in(d, wb, calc);
            if let Some(h) = held.flatten() {
                if self.keys.get(d.wb.active_sheet()) == Some(&h.sheet) {
                    let two = self.axes_of(&h.sheet);
                    let ranges: Vec<RangeRef> = h.ranges.iter().filter_map(|r| range_at(r, &two)).collect();
                    if let Some(active) = cell_near(&h.active, &two) {
                        d.selection = Selection { active, anchor: cell_near(&h.anchor, &two).unwrap_or(active), ranges };
                        if !d.selection.contains(active) {
                            d.selection = Selection::at(active);
                        }
                    }
                }
            }
            d.uid
        };
        if moved {
            MOVED.with(|m| {
                let mut m = m.borrow_mut();
                for (k, now) in &self.axes {
                    if let (Some(u), Some(was)) = (self.uids.get(k), was.get(k)) {
                        m.entry(u.get()).and_modify(|x| x.1 = now.clone()).or_insert_with(|| (was.clone(), now.clone()));
                    }
                }
            });
            // what was cut is by its place, which is another's now
            if app.clipboard.as_ref().is_some_and(|c| c.cut && c.doc_uid == doc) {
                app.clipboard = None;
            }
        }
    }

    fn comments(app: &mut Session, ops: &[Op]) -> Vec<Done> {
        let Some(d) = app.active_mut() else { return Vec::new() };
        let done = crate::comments::take(Arc::make_mut(&mut d.wb), ops);
        d.revision += 1;
        done
    }

    fn mark(app: &Session) -> u64 {
        app.active().map_or(0, |d| d.undo.len() as u64 + d.evicted)
    }
    fn steps(_: &mut Session) -> Vec<(bool, u64)> {
        gridcraft_engine::take_steps()
    }

    fn hold(&self, _: &Shared, app: &Session) -> Option<Held> {
        app.active().and_then(|d| Grid::hold(self, d))
    }
    fn place(&self, _: &Shared, app: &Session) -> Value {
        match app.active().and_then(|d| Grid::hold(self, d)) {
            Some(h) => json!({ "s": h.sheet, "c": h.active, "r": h.ranges.iter().take(16).collect::<Vec<_>>() }),
            None => Value::Null,
        }
    }
    fn show(&mut self, _: &Shared, _: &mut Session, others: &[Other]) {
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
    fn blob(&mut self, sh: &Shared, hash: &str, bytes: Vec<u8>, app: &mut Session) -> bool {
        let Some(wb) = Grid::blob(self, sh, hash, bytes) else { return false };
        if let Some(d) = app.active_mut() {
            self.show_in(d, wb, Recalc::Cells(Vec::new()));
        }
        true
    }
}
