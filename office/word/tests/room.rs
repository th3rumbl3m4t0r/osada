//! WordCraft's own engine, several people in one document: whatever they do, they end with the same.

use osada_testing::{afresh, differ, frame, hear, params, people, say, settle, Person, Rng};
use osada_word::{canonical, Word};
use osada_sync::loro::ToJson;
use serde_json::{json, Value};
use wordcraft_engine::doc::{Block, Document, Pos};
use wordcraft_engine::{Selection, Session};

fn session(d: &Document) -> Session {
    let mut s = Session::new(d.clone());
    s.set_document(d.clone());
    s
}
fn sample() -> Document {
    wordcraft_engine::sample::sample_document()
}
fn room(n: usize, d: &Document) -> Vec<Person<Word>> {
    people((0..n).map(|i| { let mut s = session(d); s.author = format!("P{i}"); s }).collect())
}
fn same(p: &[Person<Word>], what: &str) {
    let first = canonical(&p[0].app.doc);
    for (i, x) in p.iter().enumerate().skip(1) {
        if let Some(d) = differ(&first, &canonical(&x.app.doc), "") {
            panic!("{what}: 0 and {i} differ at {d}");
        }
    }
}
fn run(p: &mut Person<Word>, id: &str, v: Value) -> bool {
    let ok = p.app.run(id, &v).is_ok();
    frame(p);
    ok
}
fn undo(p: &mut Person<Word>) -> bool {
    let did = p.app.undo();
    frame(p);
    did
}
fn redo(p: &mut Person<Word>) -> bool {
    let did = p.app.redo();
    frame(p);
    did
}
fn at(p: &mut Person<Word>, block: usize, off: usize) {
    let pos = p.app.doc.clamp(&Pos::body(block, off));
    p.app.sel = Selection::caret(pos);
}
fn text(d: &Document) -> String {
    d.body.iter().map(|b| match &**b { Block::Para(p) => p.text.clone() + "\n", Block::Table(_) => "[table]\n".into() }).collect()
}

/// What goes into the room comes out of it as it was: the sample, and every document under $CORPUS
/// (LibreOffice's own tests' files, for one).
#[test]
fn the_document_survives_the_room() {
    let mut docs = vec![("sample".to_string(), None), ("empty".into(), None)];
    docs.extend(osada_testing::corpus("docx").into_iter().map(|p| (p.display().to_string(), Some(p))));
    let (mut bad, mut ok, mut wont, mut slow) = (Vec::new(), 0, 0, Vec::new());
    for (name, path) in &docs {
        let d = match path {
            None if name == "sample" => sample(),
            None => Document::new(),
            Some(p) => match std::panic::catch_unwind(|| wordcraft_engine::io::open_bytes("a.docx", &std::fs::read(p).unwrap())) {
                Ok(Ok(d)) => d,
                _ => {
                    wont += 1;
                    continue;
                }
            },
        };
        let t = std::time::Instant::now();
        match std::panic::catch_unwind(|| differ(&canonical(&d), &canonical(&room(2, &d)[1].app.doc), "")) {
            Ok(None) => ok += 1,
            Ok(Some(x)) => bad.push(format!("{name}: {x}")),
            Err(_) => bad.push(format!("{name}: panic")),
        }
        if t.elapsed().as_millis() > 1500 {
            slow.push(format!("{name} {} ms", t.elapsed().as_millis()));
        }
    }
    println!("{} documents: {ok} as they were, {wont} don't open; slow: {}", docs.len(), slow.join(", "));
    assert!(bad.is_empty(), "{} of {}:\n{}", bad.len(), docs.len(), bad.join("\n"));
}

#[test]
fn two_write_in_one_paragraph() {
    let mut p = room(2, &Document::new());
    for i in 0..60 {
        for (k, x) in p.iter_mut().enumerate() {
            let len = match &*x.app.doc.body[0] { Block::Para(p) => p.text.len(), _ => 0 };
            at(x, 0, if k == 0 { 0 } else { len });
            assert!(run(x, "text.insert", json!({ "text": format!("{}{i} ", ["a", "b"][k]) })));
        }
        settle(&mut p);
        same(&p, "typing");
    }
    let t = text(&p[0].app.doc);
    for i in 0..60 {
        assert!(t.contains(&format!("a{i} ")) && t.contains(&format!("b{i} ")), "lost {i}: {t}");
    }
}

/// Undo takes back one's own, whatever the others did since; redo brings it again.
#[test]
fn undo_is_ones_own() {
    let mut p = room(2, &Document::new());
    run(&mut p[0], "text.insert", json!({ "text": "Hello world" }));
    settle(&mut p);
    at(&mut p[0], 0, 5);
    // (the caret moving is what ends a step of typing in the app)
    run(&mut p[0], "caret.left", json!({}));
    at(&mut p[0], 0, 5);
    run(&mut p[0], "text.insert", json!({ "text": " big" }));
    settle(&mut p);
    at(&mut p[1], 0, 100);
    run(&mut p[1], "text.insert", json!({ "text": "!!" }));
    settle(&mut p);
    assert_eq!(text(&p[0].app.doc), "Hello big world!!\n");
    assert!(undo(&mut p[0]));
    settle(&mut p);
    same(&p, "undo");
    assert_eq!(text(&p[0].app.doc), "Hello world!!\n");
    assert!(redo(&mut p[0]));
    settle(&mut p);
    same(&p, "redo");
    assert_eq!(text(&p[0].app.doc), "Hello big world!!\n");
    // the other's undo: theirs
    assert!(undo(&mut p[1]));
    settle(&mut p);
    same(&p, "the other's undo");
    assert_eq!(text(&p[1].app.doc), "Hello big world\n");
    // all of the first's
    while undo(&mut p[0]) {}
    settle(&mut p);
    same(&p, "all undone");
    assert_eq!(text(&p[0].app.doc), "\n");
}

/// The caret stays with its words while others write before it.
#[test]
fn the_caret_stays() {
    let mut p = room(2, &Document::new());
    run(&mut p[0], "text.insert", json!({ "text": "one two" }));
    settle(&mut p);
    at(&mut p[1], 0, 4);
    at(&mut p[0], 0, 0);
    run(&mut p[0], "text.insert", json!({ "text": "příliš \n" }));
    run(&mut p[0], "text.newParagraph", json!({}));
    settle(&mut p);
    let c = p[1].app.sel.focus.clone();
    let rest = &p[1].app.doc.para_at(&c).unwrap().text[c.off..];
    assert_eq!(rest, "two", "{c:?} in {:?}", text(&p[1].app.doc));
}

fn command(r: &mut Rng, s: &Session, id: &str, desc: &str) -> Value {
    let last = s.doc.body.len().max(1);
    params(desc, r, &mut |r, key, kind| {
        if kind.starts_with("Pos") {
            return Some(json!({ "block": r.n(last), "off": r.n(12) }));
        }
        match key {
            "path" if !kind.starts_with('[') => Some(Value::Null),
            "text" => Some(json!(["word ", "ž", "Two\nlines", "tab\there"][r.n(4)])),
            "rows" | "cols" => Some(json!(1 + r.n(4))),
            "style" if id.starts_with("para.") || id.starts_with("format.") || id.starts_with("styles.") => Some(json!(["Heading1", "Heading2", "Normal", "Quote", "Title"][r.n(5)])),
            _ => None,
        }
    })
}

/// Commands that leave this document, the process or the machine.
fn elsewhere(id: &str) -> bool {
    id.starts_with("file.") || id.starts_with("window.") || id.starts_with("speech.") || id.starts_with("macro.") || matches!(id, "edit.undo" | "edit.redo" | "edit.undoTo")
}

const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFklEQVR4nGP8z8DAwMDAxMDAwMDAAAANHQEDasKb6QAAAABJRU5ErkJggg==";

/// Puts the person where a command makes sense, with what it needs there (a picture selected, a
/// list of recipients), and says parameters the description alone does not.
fn ready(r: &mut Rng, s: &mut Session, id: &str) -> Option<Value> {
    let (group, name) = id.split_once('.').unwrap_or((id, ""));
    let paras: Vec<_> = s.doc.para_paths(wordcraft_engine::doc::StoryRef::Body).into_iter().filter(|p| p.0.len() == 1).collect();
    let here = Pos { path: r.pick(&paras).clone(), ..Default::default() };
    let mut go = |id: &str, v: Value| s.run(id, &v).is_ok();
    let caret = |s: &mut Session| s.sel = Selection::caret(here.clone());
    match (group, name) {
        ("table", "merge") => {
            caret(s);
            for (id, v) in [("insert.table", json!({ "rows": 3, "cols": 2 })), ("caret.down", json!({})), ("caret.up", json!({ "extend": true }))] {
                s.run(id, &v).ok()?;
            }
            return Some(json!({}));
        }
        ("table", "style" | "modifyStyle" | "deleteStyle" | "eraser" | "resizeDrag" | "insertAt" | "moveDrag" | "fitColumn") => {
            go("table.newStyle", json!({ "name": "Ours" }));
            return match name {
                "style" | "deleteStyle" => Some(json!({ "style": "Ours" })),
                "modifyStyle" => Some(json!({ "style": "Ours", "shading": "FF0000" })),
                _ => None,
            };
        }
        ("picture", _) | ("arrange" | "object", "wrap" | "wrapText" | "position" | "rotate" | "altText" | "moveWithText") => {
            caret(s);
            s.run("insert.picture", &json!({ "data": PNG, "width": 60 })).ok()?;
            return match name {
                "change" => Some(json!({ "data": PNG })),
                "removeBackground" => Some(json!({ "tolerance": 20 })),
                _ => None,
            };
        }
        ("arrange", "group" | "ungroup" | "align") => {
            caret(s);
            for (id, v) in [
                ("insert.shape", json!({ "kind": "rectangle", "width": 100, "height": 50 })),
                ("arrange.bounds", json!({ "page": 0, "x": 100, "y": 150 })),
                ("select.collapse", json!({ "end": true })),
                ("insert.shape", json!({ "kind": "ellipse", "width": 60, "height": 40 })),
                ("arrange.bounds", json!({ "page": 0, "x": 300, "y": 200 })),
                ("select.addObject", json!({ "index": 0 })),
            ] {
                s.run(id, &v).ok()?;
            }
            if name == "ungroup" {
                s.run("arrange.group", &json!({})).ok()?;
            }
        }
        ("shape", "connect") => {
            caret(s);
            s.run("insert.shape", &json!({ "kind": "straightConnector", "width": 100, "height": 50 })).ok()?;
            return Some(json!({ "end": { "x": 200, "y": 300, "page": 0 } }));
        }
        ("arrange", "nudge") => {
            caret(s);
            s.run("insert.picture", &json!({ "data": PNG, "width": 60 })).ok()?;
            s.run("arrange.wrap", &json!({ "wrap": "square" })).ok()?;
        }
        ("shape", "change") => {
            caret(s);
            s.run("insert.shape", &json!({ "kind": "ellipse", "width": 100, "height": 50 })).ok()?;
            return Some(json!({ "kind": "heart" }));
        }
        ("shape" | "arrange" | "object", _) => {
            caret(s);
            s.run("insert.textBox", &json!({ "text": "Box" })).ok()?;
            if name != "breakLink" && r.n(2) == 0 {
                caret(s);
                s.run("insert.shape", &json!({ "kind": "ellipse", "width": 100, "height": 50 })).ok()?;
            }
            if name == "bounds" || name == "copyTo" {
                return Some(json!({ "page": 0, "x": 120, "y": 200 }));
            }
        }
        ("wordArt", _) | ("format", "textEffects") => {
            caret(s);
            s.run("insert.wordArt", &json!({ "text": "Art" })).ok()?;
            return (name == "textEffects").then(|| json!({ "glow": 4 }));
        }
        ("chart", _) => {
            caret(s);
            s.run("insert.chart", &json!({ "type": "column", "data": { "categories": ["a", "b"], "series": [{ "name": "x", "values": [1, 2] }] } })).ok()?;
            return match name {
                "type" => Some(json!({ "type": "pie" })),
                "editData" => Some(json!({ "data": { "categories": ["a", "c"], "series": [{ "name": "y", "values": [3, 4] }] } })),
                "title" => Some(json!({ "text": "T", "title": "T" })),
                _ => None,
            };
        }
        ("smartArt", _) => {
            caret(s);
            s.run("insert.smartArt", &json!({ "layout": "process", "items": ["a", { "text": "b", "level": 1 }] })).ok()?;
            return match name {
                "items" => Some(json!({ "items": ["x", "y"] })),
                "promote" | "demote" | "itemColor" => Some(json!({ "index": 1, "color": "FF0000" })),
                _ => None,
            };
        }
        ("canvas", _) => {
            caret(s);
            s.run("insert.canvas", &json!({})).ok()?;
            s.run("insert.shape", &json!({ "kind": "rectangle", "width": 100, "height": 40 })).ok()?;
            return (name == "member").then(|| json!({ "index": 0, "x": 40, "y": 30 }));
        }
        ("draw", _) => {
            let line = json!({ "page": 0, "points": [[100, 100], [120, 110], [160, 100]] });
            if name == "stroke" {
                return Some(line);
            }
            s.run("draw.stroke", &line).ok()?;
            s.run("draw.lasso", &json!({ "page": 0, "points": [[50, 50], [300, 50], [300, 300], [50, 300]] })).ok()?;
            return match name {
                "lassoMove" => Some(json!({ "dx": 5, "dy": 6 })),
                "erase" => Some(json!({ "page": 0, "x": 120, "y": 110 })),
                _ => None,
            };
        }
        ("equation", _) => {
            caret(s);
            s.run("insert.equation", &json!({ "linear": "a/b+c^2" })).ok()?;
            return match name {
                "type" => Some(json!({ "text": "x" })),
                "deleteSurrounding" => Some(json!({ "before": 1, "after": 0 })),
                "set" => Some(json!({ "linear": "x+y" })),
                _ => None,
            };
        }
        ("mailings", "recipients") => return Some(json!({ "csv": "Name,City\nEva,Brno\nJan,Praha\n" })),
        ("mailings", _) => {
            go("mailings.recipients", json!({ "csv": "Name,City\nEva,Brno\nJan,Praha\n" }));
            caret(s);
            let _ = s.run("mailings.insertField", &json!({ "name": "Name", "field": "Name" }));
            return (name == "findRecipient").then(|| json!({ "text": "Jan" }));
        }
        ("review", "reply" | "editComment" | "resolveComment" | "deleteComment") => {
            s.sel = Selection { anchor: here.clone(), focus: Pos { off: 1, ..here.clone() } };
            let _ = s.run("caret.docStart", &json!({}));
            let _ = s.run("caret.wordRight", &json!({ "extend": true }));
            s.run("review.newComment", &json!({ "text": "hm" })).ok()?;
            let id = s.doc.comments.keys().max().copied()?;
            return Some(json!({ "id": id, "comment": id, "text": "more" }));
        }
        ("review", "combine" | "compare") => return Some(json!({ "text": "Quite another text", "author": "X" })),
        ("styles", "delete" | "rename") => {
            go("styles.create", json!({ "name": "Ours" }));
            return Some(json!({ "style": "Ours", "name": "Mine" }));
        }
        ("developer", "toggleCheckBox" | "chooseItem" | "setDate" | "removeControl" | "properties") => {
            caret(s);
            let (make, v) = match name {
                "toggleCheckBox" => ("developer.checkBox", json!({})),
                "chooseItem" => ("developer.dropDown", json!({ "index": 0 })),
                "setDate" => ("developer.datePicker", json!({ "date": "2026-03-04" })),
                _ => ("developer.plainText", json!({ "title": "T" })),
            };
            s.run(make, &json!({ "items": ["one", "two"] })).ok()?;
            return Some(v);
        }
        ("references", "citation") => return Some(json!({ "source": { "tag": "Nov24", "type": "Book", "title": "A", "author": "B", "authors": [], "year": "2024" } })),
        ("fields", _) => {
            caret(s);
            s.run("insert.field", &json!({ "instr": "AUTHOR", "result": "me" })).ok()?;
            let at = s.sel.focus.clone();
            s.sel = Selection { anchor: Pos { off: at.off.saturating_sub(3), ..at.clone() }, focus: at };
            return (name == "setCode").then(|| json!({ "instr": "DATE", "code": "DATE" }));
        }
        ("insert", "crossReference" | "deleteBookmark") => {
            caret(s);
            go2(s, "insert.bookmark", json!({ "name": "here" }));
            return Some(json!({ "to": "bookmark", "target": "here", "name": "here" }));
        }
        ("insert", "icon") => {
            let v = s.run("insert.icon", &json!({})).ok()?;
            let id = v.to_string().split("\"id\":\"").nth(1)?.split('"').next()?.to_string();
            return Some(json!({ "id": id }));
        }
        ("design", "theme" | "themeColors") => return Some(json!({ "name": "Craft" })),
        ("format", "set" | "setDefault") => return Some(json!({ "scope": "document", "props": { "bold": true, "size": 14.0 } })),
        ("para", "set" | "setDefault") => return Some(json!({ "scope": "document", "props": { "align": "center" } })),
        ("format", "enclose") => return Some(json!({ "shape": "circle", "text": "a" })),
        ("list", "define") => return Some(json!({ "levels": [{ "format": "decimal", "text": "%1)" }, { "format": "lowerLetter", "text": "%2)" }] })),
        ("edit", "pasteSpecial") => return Some(json!({ "as": "html", "html": "<p>One <b>two</b></p><table><tr><td>x</td></tr></table>" })),
        ("edit", "pasteFormat" | "insertSpike" | "pasteClipboardItem" | "pasteAllClipboard") => {
            let _ = s.run("caret.docStart", &json!({}));
            let _ = s.run("caret.wordRight", &json!({ "extend": true }));
            let _ = s.run(match name { "pasteFormat" => "edit.copyFormat", "insertSpike" => "edit.spike", _ => "edit.copy" }, &json!({}));
            return Some(json!({ "index": 0 }));
        }
        _ => {}
    }
    None
}
fn go2(s: &mut Session, id: &str, v: Value) {
    let _ = s.run(id, &v);
}

fn wander(r: &mut Rng, s: &mut Session, table: bool) {
    let mut paths = s.doc.para_paths(wordcraft_engine::doc::StoryRef::Body);
    if table && paths.iter().any(|p| p.0.len() > 1) {
        paths.retain(|p| p.0.len() > 1);
    }
    let a = r.pick(&paths).clone();
    let len = |s: &Session, p: &wordcraft_engine::doc::Path| s.doc.para_at(&Pos { path: p.clone(), ..Default::default() }).map_or(0, |p| p.text.len());
    let off = r.n(len(s, &a) + 1);
    let focus = s.doc.clamp(&Pos { path: a.clone(), off, ..Default::default() });
    let anchor = match r.n(3) {
        0 => focus.clone(),
        1 => s.doc.clamp(&Pos { off: r.n(len(s, &a) + 1), ..focus.clone() }),
        _ if a.0.len() == 1 => s.doc.clamp(&Pos::body(((a.0[0] as usize) + r.n(3)).min(s.doc.body.len() - 1), 3)),
        _ => focus.clone(),
    };
    s.sel = Selection { anchor, focus };
}

/// Where to do it, and with what.
fn plan(r: &mut Rng, s: &mut Session, id: &str, desc: &str) -> Value {
    wander(r, s, id.starts_with("table."));
    match ready(r, s, id) {
        Some(v) => v,
        None => command(r, s, id, desc),
    }
}

/// Every command WordCraft has, by its own description, one at a time: the other person has the
/// same after it, after its undo and after its redo.
#[test]
fn every_command() {
    let base = sample();
    let specs: Vec<(String, String, bool)> = Session::new(Document::new()).registry.all().iter().map(|c| (c.id.to_string(), c.params.to_string(), c.mutates)).collect();
    let mut p: Vec<Person<Word>>;
    let (mut ok, mut did, mut never) = (0, 0, Vec::new());
    let mut bad = Vec::new();
    for (i, (id, desc, mutates)) in specs.iter().enumerate() {
        if elsewhere(id) {
            continue;
        }
        let (mut worked, mut why) = (false, String::new());
        p = room(2, &base);
        for t in 0..6 {
            let mut r = Rng::new((i * 31 + t) as u64 + 1);
            let v = plan(&mut r, &mut p[0].app, id, desc);
            frame(&mut p[0]);
            let before = p[0].app.undo_mark();
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| p[0].app.run(id, &v).map(|_| ()).map_err(|e| e.to_string()))).unwrap_or(Err("panic".into()));
            if let Err(e) = &done {
                why = format!("{v} {e}");
                continue;
            }
            worked = true;
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                settle(&mut p);
                differ(&canonical(&p[0].app.doc), &canonical(&p[1].app.doc), "").map(|d| format!("done: {d}")).or_else(|| {
                    if p[0].app.undo_mark() <= before {
                        return None;
                    }
                    let done = canonical(&p[0].app.doc);
                    did += 1;
                    undo(&mut p[0]);
                    settle(&mut p);
                    if let Some(d) = differ(&canonical(&p[0].app.doc), &canonical(&p[1].app.doc), "") {
                        return Some(format!("undone: {d}"));
                    }
                    redo(&mut p[0]);
                    settle(&mut p);
                    differ(&canonical(&p[0].app.doc), &canonical(&p[1].app.doc), "").map(|d| format!("redone: {d}")).or_else(|| differ(&done, &canonical(&p[0].app.doc), "").map(|d| format!("redone is not done: {d}")))
                })
            }));
            let wrong = match r {
                Ok(w) => w,
                Err(e) => Some(format!("panic: {}", e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default())),
            };
            if let Some(w) = wrong {
                bad.push(format!("{id} {v}: {w}"));
                break;
            }
            // not so far from the sample that nothing is left to work on
            if p[0].app.doc.body.len() > 400 || p[0].app.doc.body.len() < 5 {
                p = room(2, &base);
            }
        }
        if worked { ok += 1 } else if *mutates { never.push(format!("{id} <{desc}>: {why}")) }
    }
    println!("{} commands, {ok} ran, {did} changes undone and redone; never ran:\n{}", specs.len(), never.join("\n"));
    assert!(bad.is_empty(), "{} commands:\n{}", bad.len(), bad.join("\n"));
}

type Specs = Vec<(String, String)>;

/// Three people doing anything at once, hearing of each other late and in lumps. `look`: each is
/// compared with the room after every step, to find the one that went wrong.
fn at_once(seed: u64, base: &Document, specs: &Specs, look: bool) -> Result<(), String> {
    let mut r = Rng::new(seed);
    let mut p = room(3, base);
    let mut log = Vec::new();
    for _ in 0..80 {
        let i = r.n(3);
        match r.n(10) {
            0..=3 => {
                wander(&mut r, &mut p[i].app, false);
                let t = *r.pick(&["a", "žluťoučký ", "x\n", "."]);
                run(&mut p[i], "text.insert", json!({ "text": t }));
                log.push(format!("{i} types {t:?} at {:?}", p[i].app.sel.focus));
            }
            4..=6 => {
                let (id, desc) = r.pick(specs).clone();
                let v = plan(&mut r, &mut p[i].app, &id, &desc);
                frame(&mut p[i]);
                let at = format!("{:?}", p[i].app.sel);
                let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| p[i].app.run(&id, &v).is_ok())).unwrap_or(false);
                if ok {
                    log.push(format!("{i} {id} {v} at {at}"));
                }
            }
            7 => {
                let u = r.n(3) > 0;
                let did = if u { undo(&mut p[i]) } else { redo(&mut p[i]) };
                log.push(format!("{i} {} {did}", if u { "undo" } else { "redo" }));
            }
            8 => {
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
            let there = canonical(&afresh(&p[i], session(base)).doc);
            if let Some(d) = differ(&canonical(&p[i].app.doc), &there, "") {
                let n = log.len().saturating_sub(12);
                return Err(format!("seed {seed}: {i} (first) isn't the room (second) at {d}\n{}", log[n..].join("\n")));
            }
        }
        if r.n(4) == 0 {
            say(&mut p, i);
        }
    }
    settle(&mut p);
    settle(&mut p);
    let first = canonical(&p[0].app.doc);
    for (i, x) in p.iter().enumerate().skip(1) {
        if let Some(d) = differ(&first, &canonical(&x.app.doc), "") {
            let rooms: Vec<Value> = p.iter().map(|x| canonical(&afresh(x, session(base)).doc)).collect();
            let own: Vec<String> = p.iter().zip(&rooms).map(|(x, r)| differ(&canonical(&x.app.doc), r, "").unwrap_or("the room".into()).chars().take(300).collect()).collect();
            let deep = differ(&p[0].live.sh.doc.get_deep_value().to_json_value(), &p[i].live.sh.doc.get_deep_value().to_json_value(), "");
            return Err(format!("seed {seed}: 0 and {i} differ at {d}\nrooms: {:?}; deep {deep:?}\neach is {own:?}\n{}", differ(&rooms[0], &rooms[i], ""), log.join("\n")));
        }
    }
    // and it is a document that saves and opens
    let b = wordcraft_engine::io::save_bytes("a.docx", &p[0].app.doc).map_err(|e| format!("seed {seed}: does not save: {e}"))?;
    wordcraft_engine::io::open_bytes("a.docx", &b).map(|_| ()).map_err(|e| format!("seed {seed}: does not open: {e}"))
}

fn env(k: &str, or: u64) -> u64 {
    std::env::var(k).ok().and_then(|s| s.parse().ok()).unwrap_or(or)
}

#[test]
fn anything_at_once() {
    let specs: Specs = Session::new(Document::new()).registry.all().iter().filter(|c| c.mutates && !elsewhere(c.id)).map(|c| (c.id.to_string(), c.params.to_string())).collect();
    let base = sample();
    let mut bad = Vec::new();
    let first = env("SEED", 1);
    for seed in first..first + env("ROUNDS", 12) {
        let quietly = |look| std::panic::catch_unwind(|| at_once(seed, &base, &specs, look)).unwrap_or_else(|_| Err(format!("seed {seed}: panic")));
        if let Err(e) = quietly(false) {
            bad.push(quietly(true).err().map_or(e.clone(), |l| format!("{}\n{l}", e.lines().take(3).collect::<Vec<_>>().join("\n"))));
        }
    }
    assert!(bad.is_empty(), "{} bad:\n{}", bad.len(), bad.join("\n\n"));
}
