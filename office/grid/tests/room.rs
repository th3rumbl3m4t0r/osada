//! GridCraft's own engine, several people in one workbook: whatever they do, they end with the same.

use gridcraft_engine::core::CellRef;
use gridcraft_engine::model::Workbook;
use gridcraft_engine::{io, DocState, Selection, Session, Trust};
use osada_grid::{canonical, Grid};
use osada_sync::live::Model;
use osada_testing::{afresh, differ, frame, hear, params, people, say, settle, Person, Rng};
use serde_json::{json, Value};

type P = Person<Grid>;

fn session(w: &Workbook) -> Session {
    let mut s = Session::new();
    s.add_document(DocState::new(w.clone(), None, "a.xlsx".into(), Trust::Local));
    s
}
fn wb(s: &Session) -> &Workbook {
    &s.active().unwrap().wb
}
fn room(n: usize, w: &Workbook) -> Vec<P> {
    people((0..n).map(|i| { let mut s = session(w); s.prefs.user_name = format!("P{i}"); s }).collect())
}
fn same(p: &[P], what: &str) {
    let first = canonical(wb(&p[0].app));
    for (i, x) in p.iter().enumerate().skip(1) {
        if let Some(d) = differ(&first, &canonical(wb(&x.app)), "") {
            panic!("{what}: 0 and {i} differ at {d}");
        }
    }
}
/// A command of the person's, or why not.
fn does(p: &mut P, id: &str, v: Value) -> Result<Value, String> {
    let r = p.app.run(id, v);
    frame(p);
    r
}
fn run(p: &mut P, id: &str, v: Value) {
    does(p, id, v.clone()).unwrap_or_else(|e| panic!("{id} {v}: {e}"));
}
fn undo(p: &mut P) -> bool {
    does(p, "edit.undo", json!({})).is_ok()
}
fn redo(p: &mut P) -> bool {
    does(p, "edit.redo", json!({})).is_ok()
}
fn set(p: &mut P, cell: &str, v: &str) {
    run(p, "cell.set", json!({ "cell": cell, "input": v }));
}
fn at(cell: &str) -> CellRef {
    CellRef::parse(cell).unwrap()
}
fn shown(c: &gridcraft_engine::model::Cell) -> String {
    c.value.to_text().unwrap_or_else(|e| format!("{e:?}"))
}
/// What a cell shows: its formula, or its value; then the result.
fn cell(s: &Session, c: &str) -> String {
    let (sh, c) = match c.split_once('!') {
        Some((n, c)) => (wb(s).sheets.iter().find(|x| x.name == n).map(|x| &**x).unwrap(), c),
        None => (wb(s).active().unwrap(), c),
    };
    let Some(x) = sh.cells.get(at(c)) else { return String::new() };
    match &x.formula {
        Some(f) => format!("={} -> {}", f.text, shown(x)),
        None => shown(x),
    }
}
fn all(p: &[P], c: &str, want: &str) {
    for (i, x) in p.iter().enumerate() {
        assert_eq!(cell(&x.app, c), want, "{c} of {i}");
    }
}

/// A workbook with something of everything.
fn sample() -> Workbook {
    let mut s = session(&gridcraft_engine::sample::build("sales").unwrap());
    let first = wb(&s).sheets[0].name.clone();
    for (id, v) in [
        ("home.insertSheet", json!({ "name": "Data" })),
        ("range.setValues", json!({ "range": "A1", "values": [["Region", "Item", "Sales", "Day"], ["East", "Tea", 12, 1], ["West", "Tea", 7, 2], ["East", "Milk", 3, 3], ["North", "Bread", 21, 4], ["West", "Milk", 9, 5], ["East", "Tea", 14, 6]] })),
        ("insert.table", json!({ "range": "A1:D7", "name": "Sold" })),
        ("range.setValues", json!({ "range": "F1", "values": [["Total", "=SUM(Sold[Sales])"], ["East", "=SUMIF(A2:A7,F2,C2:C7)"], ["Rows", "=ROWS(A:A)"], ["Here", "=G1*2+$C$2"], ["List", "=SUM(C2,C4:C5,C7)"]] })),
        ("home.insertSheet", json!({ "name": "Sum" })),
        ("range.setValues", json!({ "range": "A1", "values": [["All", "=Data!G1"], ["Mean", "=AVERAGE(Data!C2:C7)"], ["Text", "žluť & \"x\""]] })),
        ("home.mergeCells", json!({ "range": "A5:C6" })),
        ("review.newComment", json!({ "cell": "A1", "text": "see" })),
        ("review.newNote", json!({ "cell": "B2", "text": "a note" })),
        ("insert.link", json!({ "cell": "A3", "target": "https://example.org/", "text": "there" })),
        ("home.rowHeight", json!({ "rows": "2:2", "height": 40 })),
        ("home.columnWidth", json!({ "cols": "B:B", "width": 120 })),
        ("formulas.defineName", json!({ "name": "Total", "refersTo": "=Data!$G$1" })),
        ("cell.set", json!({ "cell": "B4", "input": "=Total+1" })),
        ("home.conditionalFormat", json!({ "range": "B1:B4", "rule": { "type": "cellIs", "operator": "greaterThan", "value": "20", "format": { "fill": "FFC7CE" } } })),
        ("data.validation", json!({ "range": "D1:D9", "type": "list", "formula1": "a,b,c" })),
        ("sheet.activate", json!({ "sheet": first })),
    ] {
        s.run(id, v.clone()).unwrap_or_else(|e| panic!("sample: {id} {v}: {e}"));
    }
    wb(&s).clone()
}

/// What goes into the room comes out of it as it was: the samples, and every workbook under
/// $CORPUS (LibreOffice's own tests' files, for one).
#[test]
fn the_workbook_survives_the_room() {
    let mut docs: Vec<(String, Option<std::path::PathBuf>)> = ["ours", "budget", "sales", "grades", "empty"].iter().map(|n| (n.to_string(), None)).collect();
    docs.extend(osada_testing::corpus("xlsx").into_iter().map(|p| (p.display().to_string(), Some(p))));
    let (mut bad, mut ok, mut wont, mut slow) = (Vec::new(), 0, 0, Vec::new());
    for (name, path) in &docs {
        let w = match path {
            None if name == "ours" => sample(),
            None => gridcraft_engine::sample::build(name).unwrap_or_else(Workbook::new),
            Some(p) => match std::panic::catch_unwind(|| io::open_bytes("a.xlsx", &std::fs::read(p).unwrap())) {
                Ok(Ok((w, _))) => w,
                _ => {
                    wont += 1;
                    continue;
                }
            },
        };
        let t = std::time::Instant::now();
        match std::panic::catch_unwind(|| differ(&canonical(&w), &canonical(wb(&room(2, &w)[1].app)), "")) {
            Ok(None) => ok += 1,
            Ok(Some(x)) => bad.push(format!("{name}: {x}")),
            Err(_) => bad.push(format!("{name}: panic")),
        }
        if t.elapsed().as_millis() > 1500 {
            slow.push(format!("{name} {} ms", t.elapsed().as_millis()));
        }
    }
    println!("{} workbooks: {ok} as they were, {wont} don't open; slow: {}", docs.len(), slow.join(", "));
    assert!(bad.is_empty(), "{} of {}:\n{}", bad.len(), docs.len(), bad.join("\n"));
}

#[test]
fn two_write_and_it_is_calculated() {
    let mut p = room(2, &Workbook::new());
    set(&mut p[0], "A1", "2");
    set(&mut p[1], "A2", "3");
    set(&mut p[0], "B1", "=SUM(A1:A9)*A2");
    settle(&mut p);
    same(&p, "cells");
    all(&p, "B1", "=SUM(A1:A9)*A2 -> 15");
    set(&mut p[1], "A3", "5");
    settle(&mut p);
    all(&p, "B1", "=SUM(A1:A9)*A2 -> 30");
    // one cell, two at once: one of them wins, the same at both
    set(&mut p[0], "C1", "first");
    set(&mut p[1], "C1", "second");
    settle(&mut p);
    same(&p, "one cell");
    // its words of one, its look of the other
    set(&mut p[0], "C1", "words");
    run(&mut p[1], "home.bold", json!({ "range": "C1", "on": true }));
    settle(&mut p);
    same(&p, "words and look");
    let w = wb(&p[1].app);
    let c = w.active().unwrap().cells.get(at("C1")).unwrap();
    assert!(w.styles.get(c.style).font.bold && c.value.to_text().unwrap() == "words");
}

/// One puts lines in while the other writes: everything stays with its line, formulas as well.
#[test]
fn lines_put_in_and_taken_out() {
    let mut p = room(2, &Workbook::new());
    for r in 1..=6 {
        set(&mut p[0], &format!("A{r}"), &r.to_string());
    }
    set(&mut p[0], "B1", "=SUM(A1:A6)");
    set(&mut p[0], "B2", "=A4");
    settle(&mut p);
    run(&mut p[0], "home.insertRows", json!({ "rows": "3:4" }));
    set(&mut p[1], "A4", "40");
    set(&mut p[1], "C5", "=A5+A4");
    settle(&mut p);
    same(&p, "rows in");
    all(&p, "A6", "40");
    all(&p, "C7", "=A7+A6 -> 45");
    all(&p, "B1", "=SUM(A1:A8) -> 57");
    all(&p, "B2", "=A6 -> 40");
    // both at the same place
    run(&mut p[0], "home.insertRows", json!({ "rows": "3:3" }));
    set(&mut p[0], "A3", "100");
    run(&mut p[1], "home.insertRows", json!({ "rows": "3:3" }));
    set(&mut p[1], "A3", "200");
    settle(&mut p);
    same(&p, "both put a row in");
    all(&p, "B1", "=SUM(A1:A10) -> 357");
    // one takes a row out the other writes in
    run(&mut p[0], "home.deleteRows", json!({ "rows": "1:1" }));
    set(&mut p[1], "D1", "gone with it");
    run(&mut p[1], "home.insertColumns", json!({ "cols": "A:A" }));
    settle(&mut p);
    same(&p, "out and in");
    all(&p, "C1", "=B7 -> 40");
    assert!(undo(&mut p[0]));
    settle(&mut p);
    same(&p, "the row back");
    all(&p, "C1", "=SUM(B1:B10) -> 357");
    all(&p, "C2", "=B8 -> 40");
    assert!(undo(&mut p[1]));
    settle(&mut p);
    same(&p, "the column out");
    all(&p, "B2", "=A8 -> 40");
}

/// Undo takes back one's own, whatever the others did since; redo brings it again.
#[test]
fn undo_is_ones_own() {
    let mut p = room(2, &Workbook::new());
    set(&mut p[0], "A1", "one");
    set(&mut p[0], "A2", "two");
    settle(&mut p);
    set(&mut p[1], "B1", "other");
    set(&mut p[1], "A2", "changed");
    settle(&mut p);
    assert!(undo(&mut p[0]));
    settle(&mut p);
    same(&p, "undo");
    all(&p, "B1", "other");
    assert!(undo(&mut p[0]));
    settle(&mut p);
    all(&p, "A1", "");
    assert!(redo(&mut p[0]));
    settle(&mut p);
    same(&p, "redo");
    all(&p, "A1", "one");
    all(&p, "B1", "other");
}

/// The selection and the view stay one's own, and go with their lines.
#[test]
fn the_selection_goes_with_its_cells() {
    let mut p = room(2, &sample());
    run(&mut p[1], "sheet.activate", json!({ "sheet": "Data" }));
    run(&mut p[1], "selection.set", json!({ "range": "B3:C5" }));
    let _ = does(&mut p[1], "view.zoom", json!({ "percent": 150 }));
    run(&mut p[0], "home.insertRows", json!({ "rows": "1:2" }));
    run(&mut p[0], "sheet.activate", json!({ "sheet": "Data" }));
    run(&mut p[0], "home.insertColumns", json!({ "cols": "A:A" }));
    run(&mut p[0], "home.insertSheet", json!({ "name": "New", "before": 0 }));
    run(&mut p[0], "sheet.activate", json!({ "sheet": "Data" }));
    run(&mut p[0], "home.insertRows", json!({ "rows": "1:1" }));
    settle(&mut p);
    same(&p, "all of it");
    let d = p[1].app.active().unwrap();
    assert_eq!((d.wb.active().unwrap().name.as_str(), d.selection.active.a1(), d.selection.ranges[0].a1()), ("Data", "C4".into(), "C4:D6".into()));
    assert_eq!((d.wb.active().unwrap().zoom, p[0].app.active().unwrap().wb.active().unwrap().zoom), (150, 100));
}

#[test]
fn sheets_and_who_uses_them() {
    let mut p = room(2, &sample());
    run(&mut p[0], "sheet.rename", json!({ "sheet": "Data", "name": "Dáta" }));
    set(&mut p[1], "Z1", "=Data!C3+1");
    settle(&mut p);
    same(&p, "renamed");
    all(&p, "Z1", "=Dáta!C3+1 -> 8");
    all(&p, "Sum!B1", "=Dáta!G1 -> 66");
    // out while the other writes in it
    run(&mut p[0], "home.deleteSheet", json!({ "sheet": "Dáta" }));
    run(&mut p[1], "cell.set", json!({ "sheet": "Dáta", "cell": "C3", "input": "8" }));
    settle(&mut p);
    same(&p, "out");
    assert!(undo(&mut p[0]));
    settle(&mut p);
    same(&p, "back");
    all(&p, "Z1", "=Dáta!C3+1 -> 9");
    all(&p, "Sum!B1", "=Dáta!G1 -> 67");
    // two of one name
    run(&mut p[0], "home.insertSheet", json!({ "name": "Extra" }));
    run(&mut p[1], "home.insertSheet", json!({ "name": "Extra" }));
    settle(&mut p);
    same(&p, "two of a name");
    assert_eq!(wb(&p[0].app).sheets.len(), 5);
    let mut names: Vec<String> = wb(&p[0].app).sheets.iter().map(|s| s.name.to_lowercase()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 5, "{names:?}");
}

/// Nothing happening writes nothing: people looking at a workbook don't fill the room.
#[test]
fn quiet_when_nobody_does_anything() {
    let mut p = room(2, &sample());
    settle(&mut p);
    let v = p[0].live.sh.doc.oplog_vv();
    for x in &mut p {
        for _ in 0..5 {
            frame(x);
            x.app.run("selection.move", json!({ "dr": 1, "dc": 1 })).unwrap();
            x.app.run("sheet.next", json!({})).unwrap();
            frame(x);
        }
    }
    settle(&mut p);
    for x in &p {
        assert_eq!(x.live.sh.doc.oplog_vv(), v);
    }
}

fn sheet_name(r: &mut Rng, s: &Session) -> String {
    r.pick(&wb(s).sheets).name.clone()
}
fn a1(r: &mut Rng) -> String {
    CellRef::new(r.n(12) as u32, r.n(9) as u32).a1()
}
fn area(r: &mut Rng) -> String {
    let (a, b) = (r.n(10) as u32, r.n(8) as u32);
    let (h, w) = ([0, 0, 1, 3, 6][r.n(5)], [0, 0, 1, 2, 4][r.n(5)]);
    let (x, y) = (CellRef::new(a, b).a1(), CellRef::new(a + h, b + w).a1());
    if x == y { x } else { format!("{x}:{y}") }
}
fn letter(r: &mut Rng) -> String {
    ((b'A' + r.n(8) as u8) as char).to_string()
}
fn lines(r: &mut Rng, row: bool) -> String {
    let a = r.n(9);
    let b = a + r.n(3);
    if row { format!("{}:{}", a + 1, b + 1) } else { format!("{}:{}", (b'A' + a as u8) as char, (b'A' + b as u8) as char) }
}
fn input(r: &mut Rng) -> String {
    let f = [area(r), a1(r), area(r), a1(r)];
    match r.n(10) {
        0 => format!("=SUM({})", f[0]),
        1 => format!("={}*2+${}", f[1], f[3]),
        2 => format!("=SUM({},Data!{})", f[0], f[2]),
        3 => "=SUM(Sold[Sales])".into(),
        4 => r.n(1000).to_string(),
        5 => "".into(),
        6 => format!("=IF({}>3,\"ž\",{})", f[1], f[3]),
        7 => "2.4.2026".into(),
        8 => "=Total*2".into(),
        _ => ["a", "žluťoučký", "Two words", "'007"][r.n(4)].into(),
    }
}

fn command(r: &mut Rng, s: &Session, desc: &str) -> Value {
    params(desc, r, &mut |r, key, kind| {
        Some(match key {
            "range" | "destination" if r.n(6) == 0 && kind.contains('!') => json!(format!("{}!{}", sheet_name(r, s), a1(r))),
            "range" | "source" | "target" => json!(area(r)),
            "cell" | "at" | "location" => json!(a1(r)),
            "to" if kind.contains('"') => json!(a1(r)),
            "to" | "before" if kind.contains("index") => json!(r.n(wb(s).sheets.len() + 1)),
            "before" => json!(r.n(9)),
            "rows" if kind.contains('"') || kind.is_empty() => json!(lines(r, true)),
            "cols" if kind.contains('"') || kind.is_empty() => json!(lines(r, false)),
            "sheet" => json!(sheet_name(r, s)),
            "input" => json!(input(r)),
            "values" if kind.starts_with("[[") => json!([[input(r), r.n(100)], [r.n(100), input(r)]]),
            "column" | "groupBy" => json!(letter(r)),
            "columns" if kind.starts_with('[') => json!([letter(r)]),
            "count" => json!(1 + r.n(3)),
            "name" if kind.is_empty() => json!(["Ours", "Another", "x1y", "Zoë"][r.n(4)]),
            "text" | "title" | "header" | "footer" | "author" | "subject" | "comment" if kind.is_empty() => json!(["ž", "Two words", "x"][r.n(3)]),
            "on" => json!(r.n(2) == 0),
            "width" | "height" if kind.contains("pages") => json!(1 + r.n(3)),
            "width" | "height" => json!(20 + r.n(200)),
            "color" | "fill" | "line" | "outline" => json!(["#FF0000", "#00B050", "#1F4E79"][r.n(3)]),
            "operator" if kind.starts_with("between") => json!(["between", "greater", "less"][r.n(3)]),
            "formula1" | "formula2" => json!(r.n(50).to_string()),
            "style" if kind.starts_with("{") => json!({ "font": { "bold": true }, "align": { "horizontal": "Center" } }),
            _ => return None,
        })
    })
}

/// Commands that leave this workbook, the process or the machine.
fn elsewhere(id: &str) -> bool {
    (id.starts_with("file.") && id != "file.properties") || id.starts_with("window.") || matches!(id, "edit.undo" | "edit.redo" | "link.open" | "view.newWindow" | "view.hideWindow" | "view.unhideWindow" | "view.switchWindows" | "macro.debug" | "automate.stopAction" | "macro.record" | "automate.recordActions")
}

const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFklEQVR4nGP8z8DAwMDAxMDAwMDAAAANHQEDasKb6QAAAABJRU5ErkJggg==";

fn id_in(v: &Value) -> Value {
    ["id", "control", "chart", "shape", "image", "equation", "slicer"].iter().find_map(|k| v.get(k)).cloned().unwrap_or(Value::Null)
}

/// Puts the person where a command makes sense, with what it needs there, and says the parameters
/// its description alone does not.
fn ready(r: &mut Rng, s: &mut Session, id: &str) -> Option<Value> {
    let (group, name) = id.split_once('.').unwrap_or((id, ""));
    let mut go = |id: &str, v: Value| s.run(id, v).unwrap_or_default();
    let data = json!({ "sheet": "Data" });
    let chart = json!({ "range": "A1:C7", "type": "column", "at": "H9", "title": "T" });
    let points = json!([[100, 100], [120, 101], [160, 100], [161, 140], [100, 141], [100, 100]]);
    match (group, name) {
        ("insert" | "table", "slicer" | "insertSlicer") => {
            go("sheet.activate", data);
            return Some(json!({ "table": "Sold", "column": "Region", "at": "H2" }));
        }
        ("slicer", _) => {
            go("sheet.activate", data);
            let i = id_in(&go("insert.slicer", json!({ "table": "Sold", "column": "Region", "at": "H2" })));
            go("slicer.toggle", json!({ "slicer": i, "value": "East" }));
            return Some(json!({ "slicer": i, "value": "West", "multi": r.n(2) == 0 }));
        }
        ("table", _) => {
            go("sheet.activate", data);
            go("selection.set", json!({ "range": "B3" }));
            return match name {
                "resize" => Some(json!({ "table": "Sold", "range": "A1:D5" })),
                "rename" => Some(json!({ "table": "Sold", "name": "Verkauft" })),
                "style" => Some(json!({ "table": "Sold", "style": "TableStyleLight9" })),
                "totalFunction" => {
                    go("table.totalRow", json!({ "table": "Sold", "on": true }));
                    Some(json!({ "table": "Sold", "column": "Sales", "function": "average" }))
                }
                "removeDuplicates" => Some(json!({ "table": "Sold", "columns": ["A"] })),
                "convertToRange" | "summarizePivot" => Some(json!({ "table": "Sold" })),
                _ => None,
            };
        }
        ("chart", _) => {
            go("sheet.activate", data);
            let i = id_in(&go("insert.chart", chart));
            let mut v = match name {
                "selectData" => json!({ "range": "Data!A1:C5" }),
                "setValuesRange" => json!({ "range": "D2:D6" }),
                "move" => json!({ "sheet": "Sum", "at": "B2" }),
                "changeType" => json!({ "type": "pie" }),
                "addElement" => json!({ "element": "legend", "on": true, "position": "top" }),
                "quickLayout" => json!({ "layout": 1 + r.n(6) }),
                "changeColors" => json!({ "palette": "accent2" }),
                "set" => json!({ "title": "ž", "legend": "left", "dataLabels": true }),
                "shapeFill" | "formatSelection" => json!({ "series": 0, "color": "#FF0000" }),
                "shapeOutline" => {
                    let i = id_in(&go("insert.shape", json!({ "kind": "rectangle", "at": "J3" })));
                    return Some(json!({ "kind": "shape", "id": i, "color": "#00FF00" }));
                }
                _ => json!({}),
            };
            v["chart"] = i;
            return Some(v);
        }
        ("shape", _) => {
            let i = id_in(&go("insert.textBox", json!({ "text": "Box", "at": "C3" })));
            return Some(json!({ "id": i, "text": "žž" }));
        }
        ("object" | "arrange", _) => {
            let kind = ["shape", "image", "chart", "equation"][r.n(4)];
            let one = |s: &mut Session| {
                id_in(&match kind {
                    "shape" => s.run("insert.shape", json!({ "kind": "ellipse", "at": "C3" })),
                    "image" => s.run("insert.picture", json!({ "base64": PNG, "at": "B2", "width": 40, "height": 40 })),
                    "chart" => s.run("insert.chart", json!({ "range": "A1:C7", "type": "line", "at": "H9" })),
                    _ => s.run("insert.equation", json!({ "latex": "x^2", "at": "B9" })),
                }.unwrap_or_default())
            };
            let (a, b) = (one(s), one(s));
            return Some(match name {
                "align" => json!({ "kind": kind, "ids": [a, b], "align": "right" }),
                "group" => json!({ "kind": kind, "ids": [a, b] }),
                "rotate" => {
                    let i = id_in(&s.run("insert.shape", json!({ "kind": "arrow", "at": "C3" })).unwrap_or_default());
                    json!({ "kind": "shape", "id": i })
                }
                "move" => json!({ "kind": kind, "id": a, "at": "F5", "width": 99 }),
                "setAnchorMode" => json!({ "kind": kind, "id": a, "mode": "absolute" }),
                "bringForward" => json!({ "kind": kind, "id": a, "toFront": true }),
                "sendBackward" => json!({ "kind": kind, "id": b, "toBack": true }),
                _ => json!({ "kind": kind, "id": a }),
            });
        }
        ("insert", "picture") => return Some(json!({ "base64": PNG, "at": a1(r), "placement": (["cell", "overCells"][r.n(2)]), "alt": "ž" })),
        ("insert", "button") => return Some(json!({ "at": a1(r), "text": "Do", "command": "home.bold", "params": {} })),
        ("insert", "slider" | "spinButton") => return Some(json!({ "at": a1(r), "link": "$K$1", "min": 0, "max": 50, "value": 7 })),
        ("control", _) => {
            let i = if matches!(name, "assign" | "press") { go("insert.button", json!({ "at": "B12", "text": "Do", "command": "home.bold", "params": { "range": "A1" } })) } else { go("insert.slider", json!({ "at": "B12", "link": "$K$1", "min": 0, "max": 50, "value": 7 })) };
            let i = id_in(&i);
            return Some(match name {
                "assign" => json!({ "id": i, "command": "home.italic", "params": {} }),
                "press" => json!({ "id": i, "approve": true }),
                "setValue" => json!({ "id": i, "value": 20 }),
                _ => json!({ "id": i, "max": 60, "name": "Slide" }),
            });
        }
        ("insert", "equation") => return Some(json!({ "latex": "\\frac{a}{b}", "at": a1(r) })),
        ("equation", _) => {
            let i = id_in(&go("insert.equation", json!({ "latex": "x^2", "at": "B9" })));
            return Some(json!({ "id": i, "latex": "x^3" }));
        }
        ("insert", "wordArt") => return Some(json!({ "style": "Ember", "text": "Art", "at": a1(r) })),
        ("wordArt", _) => {
            let i = id_in(&go("insert.wordArt", json!({ "text": "Art" })));
            return Some(json!({ "id": i, "text": "Ärt", "bold": true }));
        }
        ("insert", "icons") => return Some(json!({ "name": "chart", "at": a1(r) })),
        ("insert", "chart" | "recommendedCharts") => {
            go("sheet.activate", data);
            return Some(json!({ "range": "A1:C7", "type": (["column", "pie", "line"][r.n(3)]), "at": "H9" }));
        }
        ("insert", "sparkline") => return Some(json!({ "range": "C2:C7", "location": "N2", "type": "line" })),
        ("insert", "link") => return Some(json!({ "cell": a1(r), "target": "https://example.org/x", "text": "link", "tooltip": "tip" })),
        ("insert", "symbol") => return Some(json!({ "char": "€" })),
        ("draw", "stroke") => return Some(json!({ "points": points })),
        ("draw", "inkToShape") => {
            go("draw.stroke", json!({ "points": points }));
            return Some(json!({}));
        }
        ("insert", "pivotTable" | "recommendedPivotTables") => {
            go("sheet.activate", data);
            go("selection.set", json!({ "range": "B3" }));
            return Some(if name == "pivotTable" {
                json!({ "source": "Sold", "destination": (["new", "Sum!H3"][r.n(2)]), "name": "Piv", "rows": ["Region"], "values": [{ "field": "Sales", "func": "sum" }] })
            } else {
                json!({ "source": "Sold", "apply": 0 })
            });
        }
        ("pivot", _) | ("insert", "pivotChart") | ("data", "refreshAll") => {
            go("insert.pivotTable", json!({ "source": "Sold", "destination": "new", "name": "Piv", "rows": ["Region"], "values": [{ "field": "Sales", "func": "sum" }] }));
            let mut v = match name {
                "calculatedField" => json!({ "name": "Twice", "formula": "=Sales*2" }),
                "addField" => json!({ "field": "Item", "area": "columns" }),
                "removeField" => json!({ "field": "Region" }),
                "moveField" => json!({ "field": "Region", "from": "rows", "to": "columns" }),
                "valueSettings" => json!({ "field": "Sales", "func": "average" }),
                "filter" => json!({ "field": "Region", "selected": ["East"] }),
                "sort" => json!({ "field": "Region", "order": "desc" }),
                "group" => {
                    go("pivot.addField", json!({ "pivot": "Piv", "field": "Day", "area": "columns" }));
                    json!({ "field": "Day", "by": "none" })
                }
                "collapse" => json!({ "field": "Region" }),
                "layout" => json!({ "layout": "tabular", "grandTotalsRows": false }),
                "grandTotals" => json!({ "mode": "off" }),
                "subtotals" => json!({ "mode": "bottom" }),
                "reportLayout" => json!({ "layout": "outline" }),
                "style" => json!({ "style": "PivotStyleMedium9" }),
                "changeSource" => json!({ "source": "Data!$A$1:$D$5" }),
                "options" => json!({ "enableShowDetails": false }),
                "showDetails" => return Some(json!({ "cell": "B4" })),
                "pivotChart" => json!({ "type": "bar" }),
                _ => json!({}),
            };
            if name != "refreshAll" {
                v["pivot"] = json!("Piv");
            }
            return Some(v);
        }
        ("review", "replyComment" | "resolveComment" | "deleteComment" | "showNote") | ("edit", "clearComments") => {
            go("sheet.activate", json!({ "sheet": "Sum" }));
            return Some(match name { "clearComments" => json!({ "range": "A1:C3" }), "showNote" => json!({ "cell": "B2" }), _ => json!({ "cell": "A1", "text": "yes" }) });
        }
        ("review", "changeSpelling") => {
            go("cell.set", json!({ "cell": "K9", "input": "teh cat" }));
            return Some(json!({ "cell": "K9", "word": "teh", "to": "the" }));
        }
        ("review", "allowEditRanges") => return Some(json!({ "action": "add", "title": "Free", "range": "A1:B2" })),
        ("review", "unprotectSheet") => {
            go("review.protectSheet", json!({}));
            return Some(json!({}));
        }
        ("review", "protectSheet" | "protectWorkbook") => return Some(json!({})),
        ("edit", "paste" | "pasteSpecial") | ("home", "insertCopiedCells") => {
            let from = area(r);
            go("sheet.activate", json!({ "sheet": "Sum" }));
            go(if name == "paste" && r.n(2) == 0 { "edit.cut" } else { "edit.copy" }, json!({ "range": from }));
            go("selection.set", json!({ "range": a1(r) }));
            return (name == "paste").then(|| json!({}));
        }
        ("edit", "formatPainter") => {
            go("edit.formatPainter", json!({}));
            return Some(json!({ "apply": area(r) }));
        }
        ("edit", "replace") => return Some(json!({ "what": (["a", "1"][r.n(2)]), "with": "b", "all": true })),
        ("edit", "autoFill") => return Some(json!({ "source": "A1:A2", "target": "A1:A9" })),
        ("edit", "flashFill") | ("data", "flashFill") => {
            go("range.setValues", json!({ "range": "M1", "values": [["Eve Malá", "Eve"], ["Jan Nový", ""], ["Ota Starý", ""]] }));
            return Some(json!({ "range": "N1:N3" }));
        }
        ("home", "deleteSheet") | ("sheet", "rename" | "move" | "hide" | "tabColor") => return None,
        ("sheet", "unhide") => {
            go("sheet.hide", json!({ "sheet": "Sum" }));
            return Some(json!({ "sheet": "Sum" }));
        }
        ("home", "conditionalFormat") => {
            return Some(json!({ "range": area(r), "rule": ([json!({ "type": "cellIs", "operator": "lessThan", "value": "5", "format": { "fill": "FFC7CE" } }), json!({ "type": "colorScale" }), json!({ "type": "dataBar" }), json!({ "type": "top10" }), json!({ "type": "expression", "formula": "=$A1>2", "format": { "bold": true } })][r.n(5)]) }))
        }
        ("home", "clearRules") => return Some([json!({ "sheet": true }), json!({ "range": area(r) })][r.n(2)].clone()),
        ("home", "manageRules") => {
            go("sheet.activate", json!({ "sheet": "Sum" }));
            go("home.conditionalFormat", json!({ "range": "B1:B4", "rule": { "type": "top10" } }));
            return Some([json!({ "delete": 0 }), json!({ "moveDown": 0 }), json!({ "moveUp": 1 })][r.n(3)].clone());
        }
        ("home", "cellStyle") => return Some(json!({ "range": area(r), "name": "Good" })),
        ("home", "drawBorder") => return Some(json!({ "range": area(r), "edge": "grid" })),
        ("data", "sort" | "sortAscending" | "sortDescending" | "subtotal" | "filter" | "filterBy" | "clearFilter" | "reapply" | "advancedFilter" | "removeDuplicates" | "fromTableRange") => {
            go("sheet.activate", data);
            go("table.convertToRange", json!({ "table": "Sold" }));
            go("selection.set", json!({ "range": "B3" }));
            if matches!(name, "filterBy" | "clearFilter" | "reapply") {
                go("data.filter", json!({ "range": "A1:D7" }));
                go("data.filterBy", json!({ "column": "A", "values": ["East"] }));
            }
            return Some(match name {
                "sort" => json!({ "range": "A1:D7", "header": true, "keys": [{ "column": "C", "order": "desc" }] }),
                "sortAscending" | "sortDescending" => json!({ "range": "A1:D7", "column": "C" }),
                "subtotal" => json!({ "range": "A1:D7", "groupBy": "A", "columns": ["C"], "function": "sum" }),
                "filter" => json!({ "range": "A1:D7" }),
                "filterBy" => json!({ "column": "A", "values": ["West"] }),
                "advancedFilter" => json!({ "range": "A1:D7", "unique": true }),
                "removeDuplicates" => json!({ "range": "A1:D7", "columns": ["A"], "header": true }),
                "fromTableRange" => json!({ "range": "A1:D7" }),
                _ => json!({}),
            });
        }
        ("data", "textToColumns") => {
            go("cell.set", json!({ "cell": "P1", "input": "a,b,c" }));
            return Some(json!({ "range": "P1", "delimiters": [","] }));
        }
        ("data", "validation") => return Some([json!({ "range": area(r), "type": "whole", "operator": "between", "formula1": "1", "formula2": "=B2" }), json!({ "range": area(r), "type": "list", "formula1": "=$A$1:$A$4" }), json!({ "range": area(r), "type": "any" })][r.n(3)].clone()),
        ("data", "group" | "ungroup" | "hideDetail" | "showDetail" | "showLevels") => {
            let v = [json!({ "rows": "2:5" }), json!({ "cols": "B:C" })][r.n(2)].clone();
            if name != "group" {
                go("data.group", v.clone());
            }
            return Some(if name == "showLevels" { json!({ "rows": 1, "cols": 1 }) } else { v });
        }
        ("data", "fromTextCsv" | "getData") => return Some(json!({ "text": "a,b\n1,2\n3,4\n" })),
        ("data", "goalSeek" | "dataTable" | "solver" | "solverSaveModel" | "solverLoadModel" | "solverReset" | "solverReport") => {
            go("range.setValues", json!({ "range": "R1", "values": [[1], [2], ["=R1*3+R2"]] }));
            if name.starts_with("solver") && name != "solver" {
                go("data.solver", json!({ "objective": "R3", "goal": "value", "value": 20, "variables": "R1" }));
            }
            if name == "solverLoadModel" {
                go("data.solverSaveModel", json!({ "to": "T1", "overwrite": true }));
            }
            return Some(match name {
                "goalSeek" => json!({ "set": "R3", "to": 20, "changing": "R1" }),
                "dataTable" => {
                    go("range.setValues", json!({ "range": "T1", "values": [["", "=R3"], [1, ""], [2, ""]] }));
                    json!({ "range": "T1:U3", "columnInput": "R1" })
                }
                "solver" => json!({ "objective": "R3", "goal": "value", "value": 20, "variables": "R1" }),
                "solverSaveModel" => json!({ "to": "T1", "overwrite": true }),
                "solverLoadModel" => json!({ "from": "T1:T4" }),
                "solverReport" => json!({ "reports": ["answer"] }),
                _ => json!({}),
            });
        }
        ("data", "scenarioAdd" | "scenarioShow" | "scenarioDelete" | "scenarioSummary") => {
            go("range.setValues", json!({ "range": "R1", "values": [[1], [2], ["=R1*3+R2"]] }));
            let v = json!({ "name": "Best", "changing": "R1:R2", "values": [7, 8] });
            if name != "scenarioAdd" {
                go("data.scenarioAdd", v.clone());
            }
            return Some(match name { "scenarioAdd" => v, "scenarioSummary" => json!({ "resultCells": "R3" }), _ => json!({ "name": "Best" }) });
        }
        ("data", "consolidate") => return Some(json!({ "sources": ["Data!A1:C7"], "destination": "R1", "topRow": true, "leftColumn": true })),
        ("data", "forecastSheet") => {
            go("range.setValues", json!({ "range": "R1", "values": [["t", "v"], [1, 2], [2, 4], [3, 5], [4, 8], [5, 10]] }));
            return Some(json!({ "timeline": "R1:R6", "values": "S1:S6", "periods": 3 }));
        }
        ("data", "analysisToolPak") => return Some(json!({ "tool": "descriptive", "input": "Data!C2:C7", "output": "V1", "inputRange": "Data!C2:C7", "outputRange": "V1", "range": "Data!C2:C7", "destination": "V1" })),
        ("formulas", "defineName") => return Some(json!({ "name": (["Mine", "Total"][r.n(2)]), "refersTo": format!("=Data!${}$3", letter(r)) })),
        ("formulas", "deleteName" | "pasteName") => return Some(json!({ "name": "Total" })),
        ("formulas", "createFromSelection") => {
            go("range.setValues", json!({ "range": "R1", "values": [["Alfa", "Beta"], [1, 2]] }));
            return Some(json!({ "range": "R1:S2", "top": true }));
        }
        ("formulas", "insertFunction") => return Some(json!({ "name": "SUM" })),
        ("pageLayout", "size") => return Some(json!({ "paper": "A5" })),
        ("pageLayout", "background") => return Some(json!({ "clear": true })),
        ("automate" | "macro", _) => {
            go("automate.newScript", json!({ "name": "S", "commands": [{ "command": "home.bold", "params": { "range": "A1" } }] }));
            let m = json!({ "name": "M", "steps": [{ "type": "command", "id": "home.bold", "params": { "range": "A1" } }] });
            if name != "save" {
                go("macro.save", json!({ "macro": m }));
            }
            return Some(match id {
                "automate.newScript" => json!({ "name": "S2", "commands": [{ "command": "home.italic", "params": {} }] }),
                "automate.runScript" => json!({ "name": "S", "trusted": true }),
                "automate.deleteScript" => json!({ "name": "S" }),
                "macro.save" => json!({ "macro": m }),
                "macro.rename" => json!({ "name": "M", "to": "N" }),
                "macro.run" => json!({ "name": "M", "approve": true }),
                _ => json!({ "name": "M" }),
            });
        }
        ("python", _) => {
            go("python.set", json!({ "cell": "W1", "code": "1+1", "output": "value" }));
            return Some(if name == "set" { json!({ "cell": "W2", "code": "xl(\"A1\")" }) } else { json!({ "cell": "W1" }) });
        }
        ("cell", "toggleCheckbox") => {
            go("insert.checkbox", json!({ "range": "K3:K4" }));
            return Some(json!({ "cell": "K3" }));
        }
        ("home", "insertCells" | "deleteCells") => {
            go("sheet.activate", json!({ "sheet": "Sum" }));
            return Some(json!({ "range": area(r), "shift": ([["right", "down", "row", "column"], ["left", "up", "row", "column"]][(name == "deleteCells") as usize][r.n(4)]) }));
        }
        ("analysis", "addSparklines") => {
            go("range.setValues", json!({ "range": "R1", "values": [[1, 2, 3], [4, 5, 6]] }));
            return Some(json!({ "range": "R1:T2" }));
        }
        ("analysis", _) => {
            go("sheet.activate", data);
            return Some(json!({ "range": "C2:C7" }));
        }
        _ => {}
    }
    None
}

fn wander(r: &mut Rng, s: &mut Session) {
    if r.n(4) == 0 {
        let n = sheet_name(r, s);
        let _ = s.run("sheet.activate", json!({ "sheet": n }));
    }
    let _ = s.run("selection.set", json!({ "range": area(r) }));
}

/// Where to do it, and with what.
fn plan(r: &mut Rng, s: &mut Session, id: &str, desc: &str) -> Value {
    wander(r, s);
    ready(r, s, id).unwrap_or_else(|| command(r, s, desc))
}

fn said(e: Box<dyn std::any::Any + Send>) -> String {
    format!("panic: {}", e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default())
}
fn quietly<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(said)
}

/// Every command GridCraft has, by its own description, one at a time: the other person has the
/// same after it, after its undo and after its redo.
#[test]
fn every_command() {
    let base = sample();
    let only = std::env::var("ONLY").ok();
    let mut p: Vec<P>;
    let (mut ok, mut did, mut never) = (0, 0, Vec::new());
    let mut bad = Vec::new();
    let specs = gridcraft_engine::cmd::command_specs();
    for (i, c) in specs.iter().enumerate() {
        if elsewhere(c.id) || only.as_ref().is_some_and(|o| !c.id.contains(o.as_str())) {
            continue;
        }
        let (mut worked, mut why) = (false, String::new());
        for t in 0..6 {
            p = room(2, &base);
            let mut r = Rng::new((i * 31 + t) as u64 + 1);
            let v = plan(&mut r, &mut p[0].app, c.id, c.params);
            frame(&mut p[0]);
            let before = Grid::mark(&p[0].app);
            let start = canonical(wb(&p[0].app));
            if let Err(e) = quietly(|| p[0].app.run(c.id, v.clone())).and_then(|x| x) {
                why = format!("{v} {e}");
                continue;
            }
            worked = true;
            let wrong = quietly(|| {
                settle(&mut p);
                let two = |p: &[P]| differ(&canonical(wb(&p[0].app)), &canonical(wb(&p[1].app)), "");
                two(&p).map(|d| format!("done: {d}")).or_else(|| {
                    if Grid::mark(&p[0].app) <= before {
                        return None;
                    }
                    let done = canonical(wb(&p[0].app));
                    did += 1;
                    undo(&mut p[0]);
                    settle(&mut p);
                    if let Some(d) = two(&p) {
                        return Some(format!("undone: {d}"));
                    }
                    if let Some(d) = differ(&start, &canonical(wb(&p[0].app)), "") {
                        return Some(format!("undone is not as before: {d}"));
                    }
                    redo(&mut p[0]);
                    settle(&mut p);
                    two(&p).map(|d| format!("redone: {d}")).or_else(|| differ(&done, &canonical(wb(&p[0].app)), "").map(|d| format!("redone is not done: {d}")))
                })
            })
            .unwrap_or_else(Some);
            if let Some(w) = wrong {
                bad.push(format!("{} {v}: {w}", c.id));
                break;
            }
        }
        if worked { ok += 1 } else if c.undoable { never.push(format!("{} <{}>: {why}", c.id, c.params.chars().take(120).collect::<String>())) }
    }
    println!("{} commands, {ok} ran, {did} changes undone and redone; never ran:\n{}", specs.len(), never.join("\n"));
    assert!(bad.is_empty(), "{} commands:\n{}", bad.len(), bad.join("\n"));
}

/// Three people doing anything at once, hearing of each other late and in lumps. `look`: each is
/// compared with the room after every step, to find the one that went wrong.
fn at_once(seed: u64, base: &Workbook, look: bool) -> Result<(), String> {
    let specs: Vec<_> = gridcraft_engine::cmd::command_specs().iter().filter(|c| c.undoable && !elsewhere(c.id)).collect();
    let lines: Vec<_> = specs.iter().filter(|c| matches!(c.id, "home.insertRows" | "home.insertColumns" | "home.deleteRows" | "home.deleteColumns" | "home.insertCells" | "home.deleteCells" | "sheet.moveColumns" | "range.move" | "sheet.rename" | "home.insertSheet" | "home.deleteSheet" | "sheet.move" | "data.sort" | "home.mergeCells")).copied().collect();
    let mut r = Rng::new(seed);
    let mut p = room(3, base);
    let mut log = Vec::new();
    for _ in 0..60 {
        let i = r.n(3);
        match r.n(11) {
            0..=3 => {
                wander(&mut r, &mut p[i].app);
                let v = json!({ "cell": a1(&mut r), "input": input(&mut r) });
                let ok = does(&mut p[i], "cell.set", v.clone());
                log.push(format!("{i} types {v} in {} {}", wb(&p[i].app).active().unwrap().name, ok.is_ok()));
            }
            4..=7 => {
                let c = if r.n(2) == 0 { *r.pick(&specs) } else { *r.pick(&lines) };
                let v = plan(&mut r, &mut p[i].app, c.id, c.params);
                frame(&mut p[i]);
                let at = format!("{} {}", wb(&p[i].app).active().unwrap().name, p[i].app.active().unwrap().selection.active.a1());
                if quietly(|| p[i].app.run(c.id, v.clone())).is_ok_and(|x| x.is_ok()) {
                    log.push(format!("{i} {} {v} at {at}", c.id));
                }
            }
            8 => {
                let u = r.n(3) > 0;
                let did = if u { undo(&mut p[i]) } else { redo(&mut p[i]) };
                log.push(format!("{i} {} {did}", if u { "undo" } else { "redo" }));
            }
            9 => {
                say(&mut p, i);
                log.push(format!("{i} says"));
            }
            _ => {
                let n = 1 + r.n(5);
                hear(&mut p[i], n);
                log.push(format!("{i} hears {n}"));
            }
        }
        frame(&mut p[i]);
        if look {
            let there = canonical(wb(&afresh(&p[i], session(base))));
            if let Some(d) = differ(&canonical(wb(&p[i].app)), &there, "") {
                let n = log.len().saturating_sub(12);
                // what the room has of that cell
                let mut cell = String::new();
                if let Some((s, c)) = d.strip_prefix("/sheets/").and_then(|d| d.split_once("/cells/")) {
                    if let (Some(k), Some(c)) = (s.parse().ok().and_then(|n: usize| p[i].live.model.keys.get(n).cloned()), c.split('/').next().and_then(CellRef::parse)) {
                        cell = p[i].live.model.said_of(&p[i].live.sh, &k, c);
                    }
                }
                return Err(format!("seed {seed}: {i} (first) isn't the room (second) at {d}\n{cell}\n{}", log[n..].join("\n")));
            }
        }
        if r.n(4) == 0 {
            say(&mut p, i);
        }
    }
    settle(&mut p);
    settle(&mut p);
    let first = canonical(wb(&p[0].app));
    for (i, x) in p.iter().enumerate().skip(1) {
        if let Some(d) = differ(&first, &canonical(wb(&x.app)), "") {
            return Err(format!("seed {seed}: 0 and {i} differ at {d}\n{}", log.join("\n")));
        }
    }
    // and it is a workbook that saves and opens
    let b = io::save_bytes(wb(&p[0].app), "a.xlsx").map_err(|e| format!("seed {seed}: does not save: {e}"))?;
    io::open_bytes("a.xlsx", &b).map(|_| ()).map_err(|e| format!("seed {seed}: does not open: {e}"))
}

fn env(k: &str, or: u64) -> u64 {
    std::env::var(k).ok().and_then(|s| s.parse().ok()).unwrap_or(or)
}

#[test]
fn anything_at_once() {
    let base = sample();
    let mut bad = Vec::new();
    let first = env("SEED", 1);
    for seed in first..first + env("ROUNDS", 12) {
        let quietly = |look| quietly(|| at_once(seed, &base, look)).unwrap_or_else(|e| Err(format!("seed {seed}: {e}")));
        if let Err(e) = quietly(false) {
            bad.push(quietly(true).err().map_or(e.clone(), |l| format!("{}\n{l}", e.lines().take(3).collect::<Vec<_>>().join("\n"))));
        }
    }
    assert!(bad.is_empty(), "{} bad:\n{}", bad.len(), bad.join("\n\n"));
}

#[test]
fn a_selection_is_only_ones_own() {
    let mut p = room(2, &Workbook::new());
    p[0].app.active_mut().unwrap().selection = Selection::at(at("D4"));
    frame(&mut p[0]);
    settle(&mut p);
    assert_eq!(p[1].app.active().unwrap().selection.active.a1(), "A1");
}

/// A big workbook: opening it, a keystroke, taking in another's, a row put in at the top.
#[test]
fn a_big_one_is_quick() {
    let rows = env("ROWS", 20_000) as u32;
    let mut w = Workbook::new();
    let s = std::sync::Arc::make_mut(&mut w.sheets[0]);
    for r in 0..rows {
        for c in 0..10 {
            let v = if c == 0 { gridcraft_engine::core::Value::Text(format!("row {r}").into()) } else { gridcraft_engine::core::Value::Number((r * c) as f64) };
            s.set_value(CellRef::new(r, c), v);
        }
    }
    let mut t = std::time::Instant::now();
    let mut said = Vec::new();
    let mut lap = |what: &str| {
        said.push(format!("{what} {:.1} ms", t.elapsed().as_secs_f64() * 1000.0));
        t = std::time::Instant::now();
    };
    let mut p = room(2, &w);
    lap("two open it");
    for i in 0..rows / 10 {
        let _ = p[0].app.run("cell.set", json!({ "cell": format!("L{}", i + 1), "input": format!("=B{}*2", i + 1) }));
    }
    lap("formulas");
    settle(&mut p);
    lap("sent");
    for i in 0..20 {
        let _ = p[0].app.run("cell.set", json!({ "cell": "B7", "input": i.to_string() }));
    }
    lap("20 cells by the app");
    for i in 0..20 {
        set(&mut p[0], "B7", &i.to_string());
    }
    lap("20 cells with the room");
    settle(&mut p);
    lap("taken in");
    for i in 0..20 {
        set(&mut p[0], "B7", &i.to_string());
        settle(&mut p);
    }
    lap("20 times one after the other");
    run(&mut p[0], "home.insertRows", json!({ "rows": "1:1" }));
    lap("a row put in");
    settle(&mut p);
    lap("and taken in");
    set(&mut p[1], "B9", "4");
    lap("a cell after it");
    settle(&mut p);
    lap("taken in");
    let (a, b) = (wb(&p[0].app), wb(&p[1].app));
    assert!(a.sheets[0].cells.diff(&b.sheets[0].cells).is_empty());
    println!("SPEED {} cells: {}", rows * 10, said.join(", "));
}
