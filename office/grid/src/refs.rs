//! References (a formula's, a chart's) as the room has them: the sheet by its name in the room, the
//! lines by theirs. One all of whose lines are the file's is written as a reference of the file's
//! first state (`'§0'!A1`), any other as `OSADA.REF("…")`: either way a formula stays a formula,
//! so GridCraft's own walk over all it has with references does for both ways.

use std::collections::HashMap;

use gridcraft_engine::core::{CellError, CellRef, RangeRef, MAX_COLS, MAX_ROWS};
use gridcraft_engine::formula::{Anchor, Expr, RefKind, Reference, SheetSel};
use serde_json::{json, Value};

use crate::axis::{Axis, Line};

pub type Axes = HashMap<String, (Axis, Axis)>;
const CALL: &str = "OSADA.REF";
const MARK: char = '§';

/// The sheets' names in a workbook and in the room, and how their lines stand.
#[derive(Clone, Default)]
pub struct Names {
    pub key: HashMap<String, String>,
    pub name: HashMap<String, String>,
}

impl Names {
    pub fn add(&mut self, key: &str, name: &str) {
        self.key.insert(name.to_lowercase(), key.into());
        self.name.insert(key.into(), name.into());
    }
}

pub struct Refs<'a> {
    pub names: &'a Names,
    pub axes: &'a Axes,
}

/// A reference's lines, as text: rows and columns in the order the kind has them.
struct Parts {
    kind: char,
    rows: Vec<Line>,
    cols: Vec<Line>,
    abs: Vec<bool>,
}

impl Refs<'_> {
    /// Of a sheet; as in the file for one that isn't there.
    fn with<R>(&self, key: &str, f: impl FnOnce(&Axis, &Axis) -> R) -> R {
        match self.axes.get(key) {
            Some((r, c)) => f(r, c),
            None => f(&Axis::default(), &Axis::default()),
        }
    }

    /// Nothing moved and no sheet has another name than `was`: formulas read as they are.
    pub fn plain(&self, was: &Names) -> bool {
        self.axes.values().all(|(r, c)| r.plain() && c.plain()) && was.name.iter().all(|(k, n)| self.names.name.get(k) == Some(n))
    }

    // ---- to the room

    pub fn out(&self, host: &str, e: Expr) -> Expr {
        e.map(&mut |x| match x {
            Expr::Ref(r) => self.out_ref(host, r),
            x => x,
        })
    }

    fn out_ref(&self, host: &str, r: Reference) -> Expr {
        let find = |n: &str| self.names.key.get(&n.to_lowercase());
        let (sheet, key) = match &r.sheet {
            SheetSel::Current => (SheetSel::Current, host),
            SheetSel::Named(n) => match find(n) {
                Some(k) => (SheetSel::Named(format!("{MARK}{k}")), k.as_str()),
                None => return Expr::Ref(r),
            },
            SheetSel::Span(a, b) => {
                let sheet = match (find(a), find(b)) {
                    (Some(a), Some(b)) => SheetSel::Span(format!("{MARK}{a}"), format!("{MARK}{b}")),
                    _ => return Expr::Ref(r),
                };
                return Expr::Ref(Reference { sheet, kind: r.kind });
            }
        };
        let p = self.with(key, |rows, cols| parts(&r.kind, rows, cols));
        let within = |l: &[Line], max: u32| l.iter().all(|l| l.in_file().is_some_and(|n| n < max));
        if within(&p.rows, MAX_ROWS) && within(&p.cols, MAX_COLS) {
            let n = |l: &[Line], i: usize| l.get(i).and_then(Line::in_file).unwrap_or(0);
            let kind = kind(p.kind, |i| n(&p.rows, i), |i| n(&p.cols, i), &p.abs);
            return Expr::Ref(Reference { sheet, kind });
        }
        let join = |l: &[Line]| l.iter().map(Line::to_string).collect::<Vec<_>>().join(" ");
        let abs: String = p.abs.iter().map(|a| if *a { '1' } else { '0' }).collect();
        let named = if matches!(sheet, SheetSel::Current) { "" } else { key };
        Expr::Call(CALL.into(), vec![Expr::Text(format!("!{named}!{}!{abs}!{}!{}", p.kind, join(&p.rows), join(&p.cols)).into())])
    }

    // ---- from the room

    pub fn back(&self, host: &str, e: Expr) -> Expr {
        e.map(&mut |x| match x {
            Expr::Ref(r) => self.back_ref(host, r),
            Expr::Call(n, args) if n == CALL => match args.first() {
                Some(Expr::Text(t)) => self.back_call(host, t).unwrap_or(Expr::Error(CellError::Ref)),
                _ => Expr::Error(CellError::Ref),
            },
            x => x,
        })
    }

    fn back_ref(&self, host: &str, r: Reference) -> Expr {
        let lost = Expr::Error(CellError::Ref);
        let (sheet, key) = match &r.sheet {
            SheetSel::Current => (SheetSel::Current, host),
            SheetSel::Named(n) => match n.strip_prefix(MARK) {
                Some(k) => match self.names.name.get(k) {
                    Some(name) => (SheetSel::Named(name.clone()), k),
                    None => return lost,
                },
                None => return Expr::Ref(r),
            },
            SheetSel::Span(a, b) => {
                let find = |n: &str| n.strip_prefix(MARK).map(|k| self.names.name.get(k).cloned());
                let sheet = match (find(a), find(b)) {
                    (Some(Some(a)), Some(Some(b))) => SheetSel::Span(a, b),
                    (None, None) => return Expr::Ref(r),
                    _ => return lost,
                };
                return Expr::Ref(Reference { sheet, kind: r.kind });
            }
        };
        if self.axes.get(key).is_none_or(|(r, c)| r.plain() && c.plain()) {
            return Expr::Ref(Reference { sheet, kind: r.kind });
        }
        let p = parts(&r.kind, &Axis::default(), &Axis::default());
        self.with(key, |rows, cols| p.now(rows, cols)).map_or(lost, |kind| Expr::Ref(Reference { sheet, kind }))
    }

    fn back_call(&self, host: &str, t: &str) -> Option<Expr> {
        let f: Vec<&str> = t.split('!').collect();
        let &[_, key, kind, abs, rows, cols] = f.as_slice() else { return None };
        let lines = |s: &str| s.split(' ').filter(|l| !l.is_empty()).map(Line::parse).collect::<Option<Vec<_>>>();
        let p = Parts { kind: kind.chars().next()?, rows: lines(rows)?, cols: lines(cols)?, abs: abs.chars().map(|c| c == '1').collect() };
        let sheet = if key.is_empty() { SheetSel::Current } else { SheetSel::Named(self.names.name.get(key)?.clone()) };
        let kind = self.with(if key.is_empty() { host } else { key }, |rows, cols| p.now(rows, cols))?;
        Some(Expr::Ref(Reference { sheet, kind }))
    }
}

fn parts(k: &RefKind, rows: &Axis, cols: &Axis) -> Parts {
    let (r, c) = (|n: u32| rows.line(n), |n: u32| cols.line(n));
    match k {
        RefKind::Cell(a) => Parts { kind: 'c', rows: vec![r(a.row)], cols: vec![c(a.col)], abs: vec![a.row_abs, a.col_abs] },
        RefKind::Range(a, b) => {
            Parts { kind: 'r', rows: vec![r(a.row), r(b.row)], cols: vec![c(a.col), c(b.col)], abs: vec![a.row_abs, a.col_abs, b.row_abs, b.col_abs] }
        }
        RefKind::Rows(a, x, b, y) => Parts { kind: 'R', rows: vec![r(*a), r(*b)], cols: vec![], abs: vec![*x, *y] },
        RefKind::Cols(a, x, b, y) => Parts { kind: 'C', rows: vec![], cols: vec![c(*a), c(*b)], abs: vec![*x, *y] },
    }
}

fn kind(k: char, r: impl Fn(usize) -> u32, c: impl Fn(usize) -> u32, abs: &[bool]) -> RefKind {
    let f = |i: usize| abs.get(i).copied().unwrap_or(false);
    let at = |i: usize, j: usize| Anchor { row: r(i), col: c(i), row_abs: f(j), col_abs: f(j + 1) };
    match k {
        'r' => RefKind::Range(at(0, 0), at(1, 2)),
        'R' => RefKind::Rows(r(0), f(0), r(1), f(1)),
        'C' => RefKind::Cols(c(0), f(0), c(1), f(1)),
        _ => RefKind::Cell(at(0, 0)),
    }
}

/// Two lines (or one) as they stand now, in the order they came in; none: gone.
fn now(axis: &Axis, l: &[Line], max: u32) -> Option<[u32; 2]> {
    match l {
        [] => Some([0, 0]),
        [a] => axis.index(a).ok().filter(|i| *i < max).map(|i| [i, i]),
        [a, b, ..] => {
            let (lo, hi) = axis.span(a, b).filter(|s| s.0 < max)?;
            let hi = hi.min(max - 1);
            Some(if a <= b { [lo, hi] } else { [hi, lo] })
        }
    }
}

impl Parts {
    fn now(&self, rows: &Axis, cols: &Axis) -> Option<RefKind> {
        let r = now(rows, &self.rows, MAX_ROWS)?;
        let c = now(cols, &self.cols, MAX_COLS)?;
        Some(kind(self.kind, |i| r[i.min(1)], |i| c[i.min(1)], &self.abs))
    }
}

// ---- cells and ranges by themselves

pub fn cell_key(at: CellRef, (rows, cols): &(Axis, Axis)) -> String {
    format!("{},{}", rows.line(at.row), cols.line(at.col))
}

pub fn cell_lines(key: &str) -> Option<(Line, Line)> {
    let (r, c) = key.split_once(',')?;
    Some((Line::parse(r)?, Line::parse(c)?))
}

/// The cell a key names, where it still is.
pub fn cell_at(key: &str, (rows, cols): &(Axis, Axis)) -> Option<CellRef> {
    let (r, c) = cell_lines(key)?;
    let at = CellRef::new(rows.index(&r).ok()?, cols.index(&c).ok()?);
    at.is_valid().then_some(at)
}

/// The same, or the one that came in its place.
pub fn cell_near(key: &str, (rows, cols): &(Axis, Axis)) -> Option<CellRef> {
    let (r, c) = cell_lines(key)?;
    let i = |x: Result<u32, u32>, max: u32| x.unwrap_or_else(|i| i).min(max - 1);
    Some(CellRef::new(i(rows.index(&r), MAX_ROWS), i(cols.index(&c), MAX_COLS)))
}

pub fn range_key(r: RangeRef, axes: &(Axis, Axis)) -> String {
    format!("{},{}", cell_key(r.start, axes), cell_key(r.end, axes))
}

pub fn range_at(key: &str, (rows, cols): &(Axis, Axis)) -> Option<RangeRef> {
    let l: Vec<Line> = key.split(',').map(Line::parse).collect::<Option<_>>()?;
    let [r0, c0, r1, c1] = l.as_slice() else { return None };
    let (r, c) = (rows.span(r0, r1)?, cols.span(c0, c1)?);
    (r.0 < MAX_ROWS && c.0 < MAX_COLS).then(|| RangeRef::new(CellRef::new(r.0, c.0), CellRef::new(r.1.min(MAX_ROWS - 1), c.1.min(MAX_COLS - 1))))
}

fn cell_of(v: &Value) -> Option<CellRef> {
    let m = v.as_object().filter(|m| m.len() == 2)?;
    let n = |k: &str| m.get(k)?.as_u64().and_then(|n| u32::try_from(n).ok());
    Some(CellRef::new(n("row")?, n("col")?))
}

/// A sheet's settings and objects as JSON have cells as `{row, col}` and ranges as `{start, end}`:
/// those become names, `{"§c": …}` and `{"§r": …}`; and the lines the print settings name.
pub fn out_value(v: &mut Value, under: &str, axes: &(Axis, Axis)) {
    if let Some(c) = cell_of(v) {
        *v = json!({ "§c": cell_key(c, axes) });
        return;
    }
    let lines = |v: &mut Value, a: &Axis| {
        for x in v.as_array_mut().into_iter().flatten() {
            if let Some(n) = x.as_u64() {
                *x = json!(a.line(n as u32).to_string());
            }
        }
    };
    match under {
        "title_rows" | "row_breaks" => return lines(v, &axes.0),
        "title_cols" | "col_breaks" => return lines(v, &axes.1),
        _ => {}
    }
    match v {
        Value::Object(m) => {
            if let (2, Some(a), Some(b)) = (m.len(), m.get("start").and_then(cell_of), m.get("end").and_then(cell_of)) {
                *v = json!({ "§r": range_key(RangeRef { start: a, end: b }, axes) });
                return;
            }
            for (k, v) in m.iter_mut() {
                out_value(v, k, axes);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|v| out_value(v, "", axes)),
        _ => {}
    }
}

/// Back again. False: what it is about is gone.
pub fn back_value(v: &mut Value, under: &str, axes: &(Axis, Axis)) -> bool {
    let here = |r: RangeRef| json!({ "start": { "row": r.start.row, "col": r.start.col }, "end": { "row": r.end.row, "col": r.end.col } });
    match under {
        "title_rows" | "title_cols" => {
            let a = if under == "title_rows" { &axes.0 } else { &axes.1 };
            let l: Vec<Line> = v.as_array().into_iter().flatten().filter_map(|x| Line::parse(x.as_str()?)).collect();
            if let [x, y] = l.as_slice() {
                *v = a.span(x, y).map_or(Value::Null, |s| json!([s.0, s.1]));
            }
            return true;
        }
        "row_breaks" | "col_breaks" => {
            let a = if under == "row_breaks" { &axes.0 } else { &axes.1 };
            for x in v.as_array_mut().into_iter().flatten() {
                if let Some(l) = x.as_str().and_then(Line::parse) {
                    *x = json!(a.index(&l).unwrap_or_else(|i| i));
                }
            }
            return true;
        }
        _ => {}
    }
    match v {
        Value::Object(m) => {
            if let Some(k) = m.get("§c").and_then(Value::as_str) {
                // (a PivotTable's report whose first line went begins at the next)
                let Some(c) = (if under == "anchor" { cell_near(k, axes) } else { cell_at(k, axes) }) else { return false };
                *v = json!({ "row": c.row, "col": c.col });
                return true;
            }
            if let Some(k) = m.get("§r").and_then(Value::as_str) {
                let Some(r) = range_at(k, axes) else { return false };
                *v = here(r);
                return true;
            }
            // a floating object (its anchor has more than a cell) stays without its cell
            let near = m.contains_key("dx");
            let mut there = true;
            for (k, v) in m.iter_mut() {
                let is = if near { v.get("§c").and_then(Value::as_str).and_then(|c| cell_near(c, axes)) } else { None };
                if let Some(c) = is {
                    *v = json!({ "row": c.row, "col": c.col });
                } else if !back_value(v, k, axes) {
                    if matches!(k.as_str(), "print_area" | "last_range") {
                        *v = Value::Null;
                    } else {
                        there = false;
                    }
                }
            }
            there
        }
        Value::Array(a) => {
            let had = !a.is_empty();
            a.retain_mut(|v| back_value(v, "", axes));
            !had || !a.is_empty()
        }
        _ => true,
    }
}
