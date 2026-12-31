//! DeckCraft's own engine, several people in one presentation: whatever they do, they end with the
//! same.

use deckcraft_engine::model::{Presentation, Shape, ShapeId, ShapeKind};
use deckcraft_engine::{CommandSpec, DocState, Session};
use osada_deck::{canonical, Deck};
use osada_sync::live::Model;
use osada_testing::{afresh, differ, frame, hear, params, people, say, settle, turn, Person, Rng};
use serde_json::{json, Value};

type P = Person<Deck>;

fn session(p: &Presentation) -> Session {
    let mut s = Session::new();
    s.add_document(DocState::new(p.clone(), None, "a.pptx".into()));
    s
}
fn doc(s: &Session) -> &Presentation {
    &s.active().unwrap().doc
}
fn room(n: usize, d: &Presentation) -> Vec<P> {
    people((0..n).map(|i| { let mut s = session(d); s.prefs.author = format!("P{i}"); s }).collect())
}
fn same(p: &[P], what: &str) {
    let first = canonical(doc(&p[0].app));
    for (i, x) in p.iter().enumerate().skip(1) {
        if let Some(d) = differ(&first, &canonical(doc(&x.app)), "") {
            panic!("{what}: 0 and {i} differ at {d}");
        }
    }
}
fn go(s: &mut Session, id: &str, v: Value) -> Value {
    s.execute(id, &v).unwrap_or_else(|e| panic!("{id} {v}: {e}"))
}
fn does(p: &mut P, id: &str, v: Value) -> Result<Value, String> {
    turn(p);
    let r = p.app.execute(id, &v).map_err(|e| e.to_string());
    frame(p);
    r
}
fn run(p: &mut P, id: &str, v: Value) -> Value {
    does(p, id, v.clone()).unwrap_or_else(|e| panic!("{id} {v}: {e}"))
}
fn undo(p: &mut P) -> bool {
    p.app.active().is_some_and(|d| !d.history.undo.is_empty()) && does(p, "edit.undo", json!({})).is_ok()
}
fn redo(p: &mut P) -> bool {
    p.app.active().is_some_and(|d| !d.history.redo.is_empty()) && does(p, "edit.redo", json!({})).is_ok()
}
fn shape<'a>(s: &'a Session, slide: usize, id: u32) -> &'a Shape {
    deckcraft_engine::model::find_shape(&doc(s).slides[slide].shapes, ShapeId(id)).unwrap_or_else(|| panic!("no shape {id} on {slide}"))
}
/// The text of a shape or a cell, its paragraphs apart by `|`.
fn text(s: &Session, slide: usize, id: u32, cell: Option<(usize, usize)>) -> String {
    let x = shape(s, slide, id);
    let b = match (&x.kind, cell) {
        (ShapeKind::Table(t), Some((r, c))) => &t.rows[r].cells[c].text,
        _ => x.text.as_ref().unwrap(),
    };
    b.paragraphs.iter().map(|p| p.text()).collect::<Vec<_>>().join("|")
}
fn all(p: &[P], id: u32, want: &str) {
    for (i, x) in p.iter().enumerate() {
        assert_eq!(text(&x.app, 0, id, None), want, "at {i}");
    }
}
fn id(v: &Value) -> u32 {
    let one = ["id", "ids", "shape"].iter().find_map(|k| v.get(k)).cloned().unwrap_or(Value::Null);
    let one = if one.is_array() { one[0].clone() } else { one };
    one.as_u64().or_else(|| one.as_str()?.parse().ok()).unwrap_or(0) as u32
}
/// Puts a shape on the slide and says its id.
fn put(s: &mut Session, id: &str, v: Value) -> u32 {
    go(s, id, v);
    s.active().unwrap().selection.shapes[0].0
}

const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFklEQVR4nGP8z8DAwMDAxMDAwMDAAAANHQEDasKb6QAAAABJRU5ErkJggg==";

/// One slide with a text box (the id said).
fn one(words: &str) -> (Presentation, u32) {
    let mut s = Session::with_new();
    let i = put(&mut s, "insert.textBox", json!({ "rect": [50, 50, 400, 200], "text": words }));
    (doc(&s).clone(), i)
}
/// A presentation with something of everything.
fn sample() -> Presentation {
    let mut s = Session::with_new();
    let t = doc(&s).slides[0].shapes[0].id.0;
    go(&mut s, "text.set", json!({ "id": t, "text": "Naše prezentace" }));
    go(&mut s, "slide.notes", json!({ "text": "said about it\nand more" }));
    go(&mut s, "comment.add", json!({ "text": "look", "x": 10, "y": 10 }));
    go(&mut s, "comment.reply", json!({ "index": 0, "text": "yes" }));
    go(&mut s, "slide.new", json!({ "layout": "titleAndContent", "title": "Things", "body": "first\nsecond\nthird" }));
    let a = put(&mut s, "shape.insert", json!({ "preset": "roundRect", "rect": [60, 300, 100, 60], "text": "box" }));
    let b = put(&mut s, "shape.insert", json!({ "preset": "ellipse", "rect": [200, 300, 100, 60] }));
    go(&mut s, "shape.connect", json!({ "from": a, "to": b }));
    go(&mut s, "animation.add", json!({ "effect": "fade", "ids": [a] }));
    go(&mut s, "animation.add", json!({ "effect": "fly", "ids": [b], "start": "afterPrevious" }));
    let c = put(&mut s, "shape.insert", json!({ "preset": "triangle", "rect": [350, 300, 50, 50] }));
    let d = put(&mut s, "shape.insert", json!({ "preset": "star5", "rect": [420, 300, 50, 50] }));
    go(&mut s, "arrange.group", json!({ "ids": [c, d] }));
    go(&mut s, "slide.new", json!({ "layout": "titleOnly", "title": "Table" }));
    let t = put(&mut s, "insert.table", json!({ "rows": 3, "cols": 3, "rect": [60, 150, 500, 150] }));
    for (r, c, x) in [(0, 0, "Name"), (0, 1, "Sold"), (1, 0, "Tea"), (1, 1, "12"), (2, 0, "Milk"), (2, 1, "7")] {
        go(&mut s, "text.set", json!({ "id": t, "cell": [r, c], "text": x }));
    }
    go(&mut s, "insert.picture", json!({ "data": PNG, "name": "p.png", "rect": [600, 150, 80, 80] }));
    go(&mut s, "transition.set", json!({ "kind": "push" }));
    go(&mut s, "slide.new", json!({ "layout": "blank" }));
    go(&mut s, "insert.chart", json!({ "type": "column", "rect": [50, 50, 400, 250], "categories": ["a", "b"], "series": [{ "name": "S", "values": [1, 2] }] }));
    go(&mut s, "insert.smartArt", json!({ "kind": "process", "items": ["One", "Two"] }));
    go(&mut s, "section.add", json!({ "name": "Second", "at": 2 }));
    go(&mut s, "insert.slideNumber", json!({}));
    go(&mut s, "slide.go", json!({ "index": 0 }));
    go(&mut s, "edit.deselect", json!({}));
    doc(&s).clone()
}

/// What goes into the room comes out of it as it was: the samples, the app's templates, and every
/// presentation under $CORPUS (LibreOffice's own tests' files, for one).
#[test]
fn the_presentation_survives_the_room() {
    let mut docs: Vec<(String, Option<std::path::PathBuf>)> = vec![("ours".into(), None)];
    docs.extend(deckcraft_engine::templates::starters().iter().map(|t| (t.name.to_string(), None)));
    docs.extend(osada_testing::corpus("pptx").into_iter().map(|p| (p.display().to_string(), Some(p))));
    let (mut bad, mut ok, mut wont, mut slow) = (Vec::new(), 0, 0, Vec::new());
    for (name, path) in &docs {
        let d = match path {
            None if name == "ours" => sample(),
            None => deckcraft_engine::templates::build(name, deckcraft_engine::geom::Size::new(960.0, 540.0)).unwrap(),
            Some(p) => match std::panic::catch_unwind(|| deckcraft_engine::cmd::file::open_presentation("a.pptx", &std::fs::read(p).unwrap())) {
                Ok(Ok(d)) => d,
                _ => {
                    wont += 1;
                    continue;
                }
            },
        };
        let t = std::time::Instant::now();
        match std::panic::catch_unwind(|| differ(&canonical(&d), &canonical(doc(&room(2, &d)[1].app)), "")) {
            Ok(None) => ok += 1,
            Ok(Some(x)) => bad.push(format!("{name}: {x}")),
            Err(_) => bad.push(format!("{name}: panic")),
        }
        if t.elapsed().as_millis() > 1500 {
            slow.push(format!("{name} {} ms", t.elapsed().as_millis()));
        }
    }
    println!("{} presentations: {ok} as they were, {wont} don't open; slow: {}", docs.len(), slow.join(", "));
    assert!(bad.is_empty(), "{} of {}:\n{}", bad.len(), docs.len(), bad.join("\n"));
}

/// Every text of a presentation, and every property, goes through the room when somebody touches
/// it: each shape's text is typed into, each shape moved.
#[test]
fn every_text_can_be_written_in() {
    let mut docs: Vec<(String, Presentation)> = vec![("ours".into(), sample())];
    docs.extend(osada_testing::corpus("pptx").into_iter().filter_map(|p| {
        let b = std::fs::read(&p).ok()?;
        Some((p.display().to_string(), std::panic::catch_unwind(|| deckcraft_engine::cmd::file::open_presentation("a.pptx", &b)).ok()?.ok()?))
    }));
    let (mut bad, mut typed) = (Vec::new(), 0);
    for (name, d) in &docs {
        let r = quietly(|| {
            // (a shape without a text has an empty one from when somebody goes in it)
            fn empty(v: &mut Vec<Shape>) {
                for s in v {
                    if s.text.is_none() && !matches!(s.kind, ShapeKind::Table(_)) { s.text = Some(Default::default()) }
                    if let ShapeKind::Group { children, .. } = &mut s.kind { empty(children) }
                }
            }
            let mut d = d.clone();
            d.slides.iter_mut().for_each(|s| empty(&mut std::sync::Arc::make_mut(s).shapes));
            let d = &d;
            let mut p = room(2, d);
            for i in 0..d.slides.len().min(12) {
                let _ = does(&mut p[0], "slide.go", json!({ "index": i }));
                let mut ids = Vec::new();
                fn walk(v: &[Shape], out: &mut Vec<u32>) {
                    v.iter().for_each(|s| { out.push(s.id.0); walk(s.children(), out) });
                }
                walk(&d.slides[i].shapes, &mut ids);
                for id in ids {
                    if does(&mut p[0], "text.edit", json!({ "id": id, "end": true })).is_ok() && does(&mut p[0], "text.insert", json!({ "text": "ž\nb" })).is_ok() {
                        typed += 1;
                    }
                    let _ = does(&mut p[0], "text.exit", json!({}));
                }
            }
            settle(&mut p);
            differ(&canonical(doc(&p[0].app)), &canonical(doc(&p[1].app)), "").or_else(|| {
                // back to what it was, by the room's undo
                let start = canonical(d);
                for _ in 0..20_000 {
                    if !undo(&mut p[0]) { break }
                }
                settle(&mut p);
                differ(&start, &canonical(doc(&p[1].app)), "").map(|d| format!("undone: {d}"))
            })
        });
        match r {
            Ok(None) => {}
            Ok(Some(x)) | Err(x) => bad.push(format!("{name}: {x}")),
        }
    }
    println!("{} presentations, {typed} texts written in", docs.len());
    assert!(bad.is_empty(), "{} of {}:\n{}", bad.len(), docs.len(), bad.join("\n"));
}

#[test]
fn two_write_in_one_text() {
    let (d, t) = one("Hello world\nsecond");
    let mut p = room(2, &d);
    run(&mut p[0], "text.edit", json!({ "id": t, "at": [0, 5] }));
    run(&mut p[1], "text.edit", json!({ "id": t, "at": [0, 11] }));
    for (a, b) in ["!", "a", "b"].iter().zip(["1", "2", "3"]) {
        run(&mut p[0], "text.insert", json!({ "text": a }));
        run(&mut p[1], "text.insert", json!({ "text": b }));
    }
    settle(&mut p);
    same(&p, "typed");
    all(&p, t, "Hello!ab world123|second");
    // the carets are where they were
    let caret = |p: &P| p.app.active().unwrap().selection.text.as_ref().unwrap().caret;
    assert_eq!((caret(&p[0]), caret(&p[1])), ((0, 8), (0, 17)));
    // a new paragraph above, and bold over what the other types in
    run(&mut p[0], "text.insert", json!({ "text": "\n" }));
    run(&mut p[1], "text.selectAll", json!({}));
    run(&mut p[1], "format.bold", json!({ "on": true }));
    settle(&mut p);
    same(&p, "split and bold");
    all(&p, t, "Hello!ab| world123|second");
    // (each key is a step of its own in DeckCraft)
    assert!((0..4).all(|_| undo(&mut p[0])));
    settle(&mut p);
    same(&p, "undone");
    all(&p, t, "Hello world123|second");
    assert!((0..3).all(|_| redo(&mut p[0])));
    settle(&mut p);
    all(&p, t, "Hello!ab world123|second");
}

/// Two at one slide: what each does to a shape stays, also to the same one.
#[test]
fn two_at_one_slide() {
    let (d, t) = one("words");
    let mut p = room(2, &d);
    turn(&mut p[0]);
    let a = put(&mut p[0].app, "shape.insert", json!({ "preset": "rect", "rect": [10, 10, 50, 50] }));
    turn(&mut p[1]);
    let b = put(&mut p[1].app, "shape.insert", json!({ "preset": "ellipse", "rect": [100, 10, 50, 50] }));
    assert_ne!(a, b, "ids of their own");
    settle(&mut p);
    same(&p, "two new ones");
    run(&mut p[0], "shape.move", json!({ "dx": 30, "dy": 0, "ids": [t] }));
    run(&mut p[1], "shape.fill", json!({ "color": "#FF0000", "ids": [t] }));
    run(&mut p[1], "text.edit", json!({ "id": t, "end": true }));
    run(&mut p[1], "text.insert", json!({ "text": " more" }));
    settle(&mut p);
    same(&p, "one shape");
    all(&p, t, "words more");
    assert_eq!(p[1].app.active().unwrap().selection.text.as_ref().unwrap().caret, (0, 10));
    // grouped by one while the other moves one of them
    run(&mut p[0], "arrange.group", json!({ "ids": [a, t] }));
    run(&mut p[1], "shape.fill", json!({ "color": "#00FF00", "ids": [a] }));
    settle(&mut p);
    same(&p, "grouped");
    all(&p, t, "words more");
    assert!(undo(&mut p[0]));
    settle(&mut p);
    same(&p, "ungrouped");
    all(&p, t, "words more");
    // out, while the other writes in it
    run(&mut p[0], "edit.delete", json!({ "ids": [t] }));
    run(&mut p[1], "text.edit", json!({ "id": t, "end": true }));
    run(&mut p[1], "text.insert", json!({ "text": "!" }));
    settle(&mut p);
    same(&p, "gone");
    assert!(undo(&mut p[0]));
    settle(&mut p);
    same(&p, "back");
    all(&p, t, "words more!");
}

/// Slides moved, put in and taken out at once; a person stays on their slide.
#[test]
fn slides_and_who_looks_at_them() {
    let mut p = room(2, &sample());
    run(&mut p[1], "slide.go", json!({ "index": 2 }));
    let on = |p: &P| p.app.active().unwrap().current_slide().unwrap().id;
    let there = on(&p[1]);
    run(&mut p[0], "slide.new", json!({ "layout": "blank", "at": 0 }));
    run(&mut p[0], "slide.move", json!({ "from": 4, "to": 1 }));
    run(&mut p[1], "slide.duplicate", json!({}));
    run(&mut p[1], "slide.go", json!({ "id": there }));
    settle(&mut p);
    same(&p, "slides");
    assert_eq!(on(&p[1]), there);
    run(&mut p[0], "slide.delete", json!({ "ids": [there] }));
    run(&mut p[1], "slide.notes", json!({ "text": "mine" }));
    settle(&mut p);
    same(&p, "taken out");
    assert!(undo(&mut p[0]));
    settle(&mut p);
    same(&p, "back");
    assert_eq!(doc(&p[0].app).slide(there).unwrap().notes.paragraphs[0].text(), "mine");
}

/// Rows and columns of a table keep their cells.
#[test]
fn a_table_by_two() {
    let d = sample();
    let mut p = room(2, &d);
    let t = d.slides[2].shapes.iter().find(|s| matches!(s.kind, ShapeKind::Table(_))).unwrap().id.0;
    for x in &mut p {
        run(x, "slide.go", json!({ "index": 2 }));
        run(x, "edit.select", json!({ "ids": [t] }));
    }
    run(&mut p[1], "text.edit", json!({ "id": t, "cell": [1, 1], "end": true }));
    run(&mut p[0], "table.insertRowAbove", json!({ "id": t, "row": 1 }));
    run(&mut p[0], "table.insertColumnLeft", json!({ "id": t, "col": 0 }));
    run(&mut p[1], "text.insert", json!({ "text": "34" }));
    settle(&mut p);
    same(&p, "a row and a column");
    assert_eq!(text(&p[0].app, 2, t, Some((2, 2))), "1234");
    assert_eq!(p[1].app.active().unwrap().selection.text.as_ref().unwrap().cell, Some((2, 2)));
    run(&mut p[1], "text.insert", json!({ "text": "5" }));
    run(&mut p[0], "table.deleteRow", json!({ "id": t, "row": 3 }));
    settle(&mut p);
    same(&p, "a row out");
    assert_eq!(text(&p[0].app, 2, t, Some((2, 2))), "12345");
    assert!(undo(&mut p[0]));
    settle(&mut p);
    same(&p, "and back");
    assert_eq!(text(&p[1].app, 2, t, Some((3, 1))), "Milk");
}

#[test]
fn undo_is_ones_own() {
    let (d, t) = one("words");
    let mut p = room(2, &d);
    run(&mut p[0], "text.set", json!({ "id": t, "text": "mine" }));
    run(&mut p[1], "shape.move", json!({ "dx": 5, "dy": 5, "ids": [t] }));
    settle(&mut p);
    let x = shape(&p[0].app, 0, t).xfrm.unwrap().x;
    assert!(undo(&mut p[0]));
    settle(&mut p);
    same(&p, "undone");
    all(&p, t, "words");
    assert_eq!(shape(&p[1].app, 0, t).xfrm.unwrap().x, x);
    assert!(redo(&mut p[0]) && undo(&mut p[1]));
    settle(&mut p);
    same(&p, "redone");
    all(&p, t, "mine");
}

/// While somebody drags a shape or composes a word, what others do comes in, and neither is lost.
#[test]
fn in_the_middle_of_a_word() {
    let (d, t) = one("ab");
    let mut p = room(2, &d);
    run(&mut p[0], "text.edit", json!({ "id": t, "end": true }));
    run(&mut p[0], "text.compose", json!({ "text": "ni" }));
    run(&mut p[1], "text.edit", json!({ "id": t, "at": [0, 0] }));
    run(&mut p[1], "text.insert", json!({ "text": "x" }));
    settle(&mut p);
    all(&p[..1], t, "xabni");
    run(&mut p[0], "text.commit", json!({ "text": "に" }));
    settle(&mut p);
    same(&p, "composed");
    all(&p, t, "xabに");
    assert!(undo(&mut p[0]));
    settle(&mut p);
    same(&p, "undone");
    all(&p, t, "xab");
}

/// Nothing happening writes nothing: people looking at a presentation don't fill the room.
#[test]
fn quiet_when_nobody_does_anything() {
    let mut p = room(2, &sample());
    settle(&mut p);
    let v = p[0].live.sh.doc.oplog_vv();
    for x in &mut p {
        for _ in 0..4 {
            frame(x);
            let _ = x.app.execute("slide.next", &json!({}));
            let _ = x.app.execute("edit.selectAll", &json!({}));
            frame(x);
        }
    }
    settle(&mut p);
    for x in &p {
        assert_eq!(x.live.sh.doc.oplog_vv(), v);
    }
}

fn ids(s: &Session) -> Vec<u32> {
    s.active().unwrap().shapes().iter().map(|s| s.id.0).collect()
}
fn some_id(r: &mut Rng, s: &Session) -> Value {
    let v = ids(s);
    if v.is_empty() { json!(0) } else { json!(*r.pick(&v)) }
}
fn place(r: &mut Rng) -> [f64; 4] {
    [r.n(600) as f64, r.n(400) as f64, 20.0 + r.n(200) as f64, 20.0 + r.n(100) as f64]
}

fn command(r: &mut Rng, s: &Session, desc: &str) -> Value {
    let slides = doc(s).slides.len();
    params(desc, r, &mut |r, key, kind| {
        Some(match key {
            "ids" if kind.contains("slide id") => json!([doc(s).slides[r.n(slides)].id.0]),
            "ids" => json!([some_id(r, s)]),
            "id" => some_id(r, s),
            "rect" => json!(place(r)),
            "x" | "y" | "dx" | "dy" => json!(r.n(200)),
            "w" | "h" | "width" | "height" => json!(10 + r.n(200)),
            "index" | "at" | "to" | "from" | "slide" if !kind.contains('[') => json!(r.n(slides + 1)),
            "color" => json!(["#FF0000", "accent2", "#1F4E79", "tx1"][r.n(4)]),
            "text" | "title" | "name" | "footerText" | "with" if !kind.contains('|') => json!(["Zoë", "Two words", "x\ny", "a"][r.n(4)]),
            "slides" if kind.starts_with('[') => json!([r.n(slides)]),
            "on" => json!(r.n(3) > 0),
            _ => return None,
        })
    })
}

/// Commands that leave this presentation, the process or the machine.
fn elsewhere(id: &str) -> bool {
    (id.starts_with("file.") && id != "file.properties") || ["window.", "show.from", "media.p", "media.t", "media.s"].iter().any(|x| id.starts_with(x)) && id != "media.posterFrame" || matches!(id, "edit.undo" | "edit.redo" | "font.rescan" | "font.add" | "review.compare" | "review.endCompare" | "review.addToDictionary")
}

fn wav() -> String {
    use base64::Engine;
    let n = 8000u32;
    let mut b = b"RIFF".to_vec();
    b.extend((36 + n).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend([1, 0, 1, 0]);
    b.extend(8000u32.to_le_bytes());
    b.extend(8000u32.to_le_bytes());
    b.extend([1, 0, 8, 0]);
    b.extend(b"data");
    b.extend(n.to_le_bytes());
    b.extend(vec![128u8; n as usize]);
    base64::engine::general_purpose::STANDARD.encode(b)
}

fn mp4() -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(include_bytes!("../../testing/data/clip.mp4"))
}

fn find(s: &Session, f: impl Fn(&Shape) -> bool) -> Option<(usize, u32)> {
    doc(s).slides.iter().enumerate().find_map(|(i, d)| d.shapes.iter().find(|s| f(s)).map(|s| (i, s.id.0)))
}

/// Puts the person where a command makes sense, with what it needs there, and says the parameters
/// its description alone does not.
fn ready(r: &mut Rng, s: &mut Session, id: &str) -> Option<Value> {
    let (group, name) = id.split_once('.').unwrap_or((id, ""));
    fn go(s: &mut Session, id: &str, v: Value) -> Value {
        s.execute(id, &v).unwrap_or_default()
    }
    fn new(s: &mut Session, id: &str, v: Value) -> u32 {
        go(s, id, v);
        s.active().unwrap().selection.shapes.first().map_or(0, |i| i.0)
    }
    let rect = json!(place(r));
    let a_box = |s: &mut Session, p: &str, at: Value| new(s, "shape.insert", json!({ "preset": p, "rect": at, "text": "in it" }));
    match (group, name) {
        ("format", _) | ("review", "replaceWord") | ("insert", "symbol") | ("text", "insert" | "delete" | "deleteSurrounding" | "compose" | "commit") => {
            let i = new(s, "insert.textBox", json!({ "rect": rect, "text": "some words\nand more\nof them" }));
            go(s, "text.edit", json!({ "id": i }));
            if r.n(2) == 0 { go(s, "text.selectAll", json!({})); } else { go(s, "text.select", json!({ "anchor": [0, 5], "caret": [1, 3] })); }
            return match name {
                "font" => Some(json!({ "family": "Georgia" })),
                "color" => Some(json!({ "color": "accent2" })),
                "language" | "languageAll" => Some(json!({ "lang": "cs-CZ" })),
                "textWarp" => Some(json!({ "preset": "textWave1" })),
                "tabs" => Some(json!({ "add": { "pos": 40, "align": "ctr" } })),
                "spacing" => Some(json!({ "pt": 3 })),
                "painterApply" => {
                    let o = a_box(s, "rect", json!([5, 5, 50, 50]));
                    go(s, "edit.select", json!({ "ids": [i] }));
                    go(s, "format.painter", json!({}));
                    Some(json!({ "ids": [o] }))
                }
                "columns" => Some(json!({ "count": 2 })),
                "fontDialog" => Some(json!({ "size": 30, "bold": true })),
                "paragraphDialog" => Some(json!({ "indentLeft": 10, "spaceBefore": 4 })),
                "case" => Some(json!({ "mode": "upper" })),
                "indent" | "outdent" if r.n(2) == 0 => { go(s, "format.indent", json!({})); Some(json!({})) }
                "replaceWord" => { go(s, "text.edit", json!({ "id": i, "at": [0, 2] })); Some(json!({ "with": "other" })) }
                "symbol" => Some(json!({ "text": "€" })),
                "deleteSurrounding" => Some(json!({ "before": 1, "after": 1 })),
                _ => None,
            };
        }
        ("text", "set") => {
            let i = new(s, "insert.textBox", json!({ "text": "some words" }));
            return Some(json!({ "id": i, "text": "new\nones" }));
        }
        ("table", _) => {
            let (n, t) = find(s, |s| matches!(s.kind, ShapeKind::Table(_)))?;
            go(s, "slide.go", json!({ "index": n }));
            go(s, "edit.select", json!({ "ids": [t] }));
            let merged = json!({ "id": t, "from": [0, 0], "to": [1, 1] });
            return Some(match name {
                "merge" => merged,
                "split" => { go(s, "table.merge", merged); json!({ "id": t, "cell": [0, 0] }) }
                "style" => json!({ "id": t, "style": "light1-accent2" }),
                "cellFill" => json!({ "id": t, "color": "#FFEE00", "cells": [[1, 1], [0, 2]] }),
                "borders" => json!({ "id": t, "which": "all", "color": "#0000FF", "width": 2 }),
                "columnWidth" => json!({ "id": t, "col": 1, "width": 90, "keepTotal": r.n(2) == 0 }),
                "rowHeight" => json!({ "id": t, "row": 1, "height": 70 }),
                "distributeRows" => { go(s, "table.rowHeight", json!({ "id": t, "row": 1, "height": 90 })); json!({ "id": t }) }
                "distributeColumns" => { go(s, "table.columnWidth", json!({ "id": t, "col": 1, "width": 90 })); json!({ "id": t }) }
                "drawLine" => json!({ "id": t, "from": [80, 155], "to": [80, 190] }),
                "eraseLine" => {
                    let d = s.active().unwrap();
                    let x = d.shape(ShapeId(t)).unwrap().xfrm.unwrap();
                    json!({ "id": t, "at": [x.x + x.w / 3.0, x.y + 10.0] })
                }
                "options" => json!({ "id": t, "totalRow": true, "bandedRows": false }),
                "cellMargins" => json!({ "id": t, "preset": "wide" }),
                "cellAlign" => json!({ "id": t, "anchor": "middle", "align": "center" }),
                "deleteRow" | "insertRowAbove" | "insertRowBelow" => json!({ "id": t, "row": r.n(3) }),
                "deleteColumn" | "insertColumnLeft" | "insertColumnRight" => json!({ "id": t, "col": r.n(3) }),
                _ => return None,
            });
        }
        ("chart", _) => {
            let c = new(s, "insert.chart", json!({ "type": "column", "rect": rect }));
            return Some(match name {
                "type" => json!({ "id": c, "type": (["pie", "line", "area"][r.n(3)]) }),
                "data" => json!({ "id": c, "categories": ["x", "y"], "series": [{ "name": "N", "values": [3, 4] }] }),
                _ => json!({ "id": c, "title": "T", "legend": "b", "dataLabels": true }),
            });
        }
        ("smartArt", _) => {
            let i = if name == "fromText" { new(s, "insert.textBox", json!({ "text": "One\nTwo" })) } else { id_of(&go(s, "insert.smartArt", json!({ "kind": "list", "items": ["One", "\tInner", "Two", "Three"] }))) };
            return Some(match name {
                "setNodes" => json!({ "id": i, "lines": ["A", "\tB", "C"] }),
                "addNode" => json!({ "id": i, "index": 0, "position": "after", "text": "New" }),
                "removeNode" | "promote" => json!({ "id": i, "index": 1 }),
                "demote" => json!({ "id": i, "index": 2 }),
                "layout" => json!({ "id": i, "kind": (["process", "cycle", "hierarchy", "pyramid", "orgChart"][r.n(5)]) }),
                "picture" => { go(s, "smartArt.layout", json!({ "id": i, "kind": "pictureList" })); json!({ "id": i, "index": 0, "data": PNG }) }
                "style" => json!({ "id": i, "style": "intense" }),
                "colors" => json!({ "id": i, "colors": "accent3" }),
                _ => json!({ "id": i }),
            });
        }
        ("picture", _) => {
            let i = new(s, "insert.picture", json!({ "data": PNG, "name": "q.png", "rect": rect }));
            return Some(match name {
                "crop" => json!({ "ids": [i], "left": 0.2, "top": 0.1 }),
                "adjust" => json!({ "ids": [i], "brightness": 0.3, "transparency": 0.2 }),
                "change" => json!({ "ids": [i], "data": PNG, "name": "other.png" }),
                "reset" => { go(s, "picture.adjust", json!({ "ids": [i], "contrast": 0.4 })); json!({ "ids": [i] }) }
                "style" => json!({ "ids": [i], "style": "simpleFrameWhite" }),
                "recolor" => json!({ "ids": [i], "preset": "sepia" }),
                "transparentColor" => json!({ "ids": [i], "color": "#FFFFFF" }),
                "removeBackground" => json!({ "ids": [i], "tolerance": 20 }),
                "compress" => { go(s, "picture.crop", json!({ "ids": [i], "left": 0.5 })); json!({ "ids": [i], "ppi": 96 }) }
                "artisticEffect" => json!({ "ids": [i], "effect": "artisticBlur" }),
                _ => json!({ "ids": [i] }),
            });
        }
        ("media", _) => {
            let i = if name == "posterFrame" { new(s, "insert.video", json!({ "data": mp4(), "name": "a.mp4" })) } else { new(s, "insert.audio", json!({ "data": wav(), "name": "a.wav" })) };
            return Some(json!({ "ids": [i], "id": i, "loop": true, "volume": 0.5 }));
        }
        ("insert", "audio") => return Some(json!({ "data": wav(), "name": "a.wav" })),
        ("insert", "video") => return Some(json!({ "data": mp4(), "name": "a.mp4" })),
        ("insert", "picture") => return Some(json!({ "data": PNG, "name": "p.png", "rect": rect })),
        ("insert", "photoAlbum" | "photoAlbumEdit") => {
            let v = json!({ "pictures": [{ "data": PNG, "name": "a.png" }, { "text": "words" }, { "data": PNG, "name": "b.png" }], "layout": "1title", "captions": true });
            if name == "photoAlbumEdit" {
                go(s, "insert.photoAlbum", v);
                return Some(json!({ "layout": "2", "frame": "simple", "pictures": [{ "data": PNG, "name": "c.png" }] }));
            }
            return Some(v);
        }
        ("insert", "icon") => return Some(json!({ "name": "star" })),
        ("insert", "table") => return Some(json!({ "rows": 2, "cols": 4 })),
        ("insert", "wordArt") => return Some(json!({ "text": "Art", "style": 2 })),
        ("insert", "dateTime") => return Some(json!({ "format": "datetime3", "update": r.n(2) == 0 })),
        ("insert", "actionButton") => return Some(json!({ "kind": "forward", "rect": rect })),
        ("insert", "smartArt") => return Some(json!({ "kind": (["list", "cycle", "matrix"][r.n(3)]), "items": ["A", "\tB", "C"] })),
        ("insert", "chart") => return Some(json!({ "type": (["pie", "bar", "scatter"][r.n(3)]) })),
        ("insert", "zoom") => return Some([json!({ "kind": "slide", "slides": [1, 2] }), json!({ "kind": "section", "sections": [0] }), json!({ "kind": "summary", "slides": [0, 2] })][r.n(3)].clone()),
        ("insert", "hyperlink") => { let i = a_box(s, "rect", rect); return Some(json!({ "ids": [i], "url": "https://example.org/", "tooltip": "t" })); }
        ("shape", "action") => { let i = a_box(s, "rect", rect); return Some(json!({ "ids": [i], "on": "click", "action": "next" })); }
        ("shape", "connect") => { let (a, b) = (a_box(s, "rect", rect), a_box(s, "ellipse", json!([300, 10, 60, 60]))); return Some(json!({ "from": a, "to": b })); }
        ("shape", "freeform") => return Some(json!({ "points": [[10, 10], [80, 20], [60, 90]], "closed": r.n(2) == 0 })),
        ("shape", "insert") => return Some(json!({ "preset": (["rect", "star5", "rightArrow"][r.n(3)]), "rect": rect, "text": "x" })),
        ("shape", "merge") => { let (a, b) = (a_box(s, "rect", json!([10, 10, 80, 80])), a_box(s, "ellipse", json!([50, 50, 80, 80]))); return Some(json!({ "op": (["union", "combine", "intersect", "subtract", "fragment"][r.n(5)]), "ids": [a, b] })); }
        ("shape", "editPoints" | "movePoint" | "addPoint" | "pointType" | "moveHandle" | "deletePoint" | "deleteSegment" | "segmentType" | "openPath" | "closePath") => {
            let i = new(s, "shape.freeform", json!({ "points": [[10, 10], [80, 20], [60, 90], [20, 70]], "closed": name != "closePath" }));
            if name == "moveHandle" { go(s, "shape.segmentType", json!({ "id": i, "segment": 1, "type": "curved" })); }
            return Some(match name {
                "editPoints" => json!({ "id": i, "on": true }),
                "movePoint" => json!({ "id": i, "index": 1, "x": 100, "y": 40 }),
                "addPoint" => json!({ "id": i, "segment": 1 }),
                "pointType" => json!({ "id": i, "index": 1, "type": "smooth" }),
                "moveHandle" => json!({ "id": i, "index": 1, "side": "in", "x": 60, "y": 5 }),
                "deleteSegment" => json!({ "id": i, "segment": 2 }),
                "segmentType" => json!({ "id": i, "segment": 1, "type": "curved" }),
                _ => json!({ "id": i, "index": 1 }),
            });
        }
        ("shape", _) => {
            let i = a_box(s, "roundRect", rect);
            return Some(match name {
                "adjust" => json!({ "ids": [i], "index": 0, "value": 30000 }),
                "change" => json!({ "ids": [i], "preset": "hexagon" }),
                "fill" => [json!({ "ids": [i], "color": "#00AA00" }), json!({ "ids": [i], "none": true }), json!({ "ids": [i], "gradient": { "stops": [[0, "#FF0000"], [1, "#0000FF"]], "angle": 45 } })][r.n(3)].clone(),
                "line" => json!({ "ids": [i], "color": "accent2", "width": 3, "dash": "dash" }),
                "effects" => json!({ "ids": [i], "shadow": "outer", "softEdges": 3 }),
                "quickStyle" => json!({ "ids": [i], "index": 12 }),
                "rename" => json!({ "id": i, "name": "Mine" }),
                "altText" => json!({ "ids": [i], "text": "what it is" }),
                "visible" => json!({ "ids": [i], "visible": false }),
                "lock" => json!({ "ids": [i], "locked": true }),
                "rotate" => json!({ "ids": [i], "deg": 30 }),
                "flip" => json!({ "ids": [i], "axis": "horizontal" }),
                "move" => json!({ "ids": [i], "dx": 10, "dy": 4 }),
                "resize" => json!({ "ids": [i], "w": 70, "h": 30 }),
                "setBounds" => json!({ "ids": [i], "x": 1, "y": 2, "w": 70, "h": 30 }),
                "sizePosition" => json!({ "ids": [i], "x": 9, "rot": 10 }),
                "smoothCorners" => json!({ "ids": [i], "smoothing": 60 }),
                _ => json!({ "ids": [i] }),
            });
        }
        ("draw", _) => return None,
        ("arrange", _) => {
            let v = [a_box(s, "rect", json!([10, 10, 40, 40])), a_box(s, "rect", json!([90, 30, 40, 40])), a_box(s, "rect", json!([200, 90, 40, 40]))];
            if matches!(name, "ungroup" | "regroup") {
                go(s, "arrange.group", json!({ "ids": v }));
                if name == "regroup" { go(s, "arrange.ungroup", json!({})); }
                return Some(json!({}));
            }
            return Some(match name {
                "reorder" => json!({ "id": v[2], "index": 0 }),
                "align" => json!({ "ids": v, "edge": "left", "to": "selection" }),
                "distribute" => json!({ "ids": v, "dir": "horizontal" }),
                "nudge" => json!({ "ids": v, "dx": 6, "dy": 0 }),
                "bringToFront" | "bringForward" => json!({ "ids": [v[0]] }),
                "sendBackward" | "sendToBack" => json!({ "ids": [v[2]] }),
                _ => json!({ "ids": v }),
            });
        }
        ("selection", "select") => return Some(json!({ "ids": [some_id(r, s)] })),
        ("selection", "showAll") => { go(s, "selection.hideAll", json!({})); return Some(json!({})); }
        ("edit", "cut" | "copy" | "duplicate" | "delete" | "paste" | "pasteSpecial" | "pasteText") => {
            let i = [a_box(s, "rect", rect), new(s, "insert.picture", json!({ "data": PNG, "name": "q.png" }))][r.n(2)];
            go(s, "edit.select", json!({ "ids": [i] }));
            if name.starts_with("paste") { go(s, if r.n(2) == 0 { "edit.copy" } else { "edit.cut" }, json!({})); }
            return Some(match name {
                "pasteSpecial" => json!({ "as": (["destinationTheme", "keepSource", "picture", "text"][r.n(4)]) }),
                "paste" => json!({}),
                "pasteText" => json!({ "text": "pasted" }),
                _ => json!({}),
            });
        }
        ("animation", _) => {
            let i = a_box(s, "rect", rect);
            if !matches!(name, "add" | "set") {
                go(s, "animation.add", json!({ "ids": [i], "effect": "fade" }));
                go(s, "animation.add", json!({ "ids": [i], "effect": "spin", "start": "withPrevious" }));
            }
            return Some(match name {
                "add" | "set" => [json!({ "ids": [i], "effect": "zoom" }), json!({ "ids": [i], "effect": "lines", "path": [[0, 0], [50, 50]] })][r.n(2)].clone(),
                "move" => json!({ "index": 1, "to": 0 }),
                "timing" => json!({ "index": 0, "duration": 900, "delay": 100 }),
                "options" => json!({ "index": 0, "textBuild": "byParagraph" }),
                "remove" => json!({ "index": 0 }),
                "painterApply" => { let o = a_box(s, "ellipse", json!([1, 1, 9, 9])); go(s, "edit.select", json!({ "ids": [i] })); go(s, "animation.painter", json!({})); json!({ "ids": [o] }) }
                _ => json!({}),
            });
        }
        ("transition", _) => {
            go(s, "transition.set", json!({ "kind": "wipe" }));
            return Some(match name {
                "set" => json!({ "kind": "push", "duration": 700 }),
                "options" => json!({ "option": "up" }),
                "sound" => json!({ "builtin": "chime" }),
                "timing" => json!({ "duration": 1200, "after": 3000 }),
                _ => json!({}),
            });
        }
        ("comment", _) => {
            go(s, "comment.add", json!({ "text": "what", "x": 5, "y": 5 }));
            return Some(json!({ "index": 0, "text": "that", "resolved": true }));
        }
        ("section", _) => return Some(match name { "add" => json!({ "name": "New", "at": 1 }), "rename" => json!({ "index": 1, "name": "Other" }), "remove" => json!({ "index": 1, "slides": r.n(2) == 0 }), "move" => json!({ "index": 1, "to": 0 }), _ => json!({}) }),
        ("guide", "add") => return Some(json!({ "vertical": true, "pos": 100 })),
        ("guide", _) => { go(s, "guide.add", json!({ "vertical": false, "pos": 50 })); return Some(json!({ "index": 0, "pos": 70 })); }
        ("master", _) => {
            go(s, "view.slideMaster", if name == "preserve" { json!({}) } else { json!({ "layout": 1 }) });
            return Some(match name { "insertPlaceholder" => json!({ "kind": "picture" }), "renameLayout" => json!({ "name": "Ours" }), "deleteLayout" => json!({ "layout": 9 }), "placeholders" => json!({ "title": false }), "preserve" => json!({ "preserve": true }), _ => json!({ "name": "Another" }) });
        }
        ("handout", _) => { go(s, "view.handoutMaster", json!({})); return Some(json!({ "date": false })); }
        ("notes", _) => { go(s, "view.notesMaster", json!({})); return Some(json!({ "footer": false })); }
        ("design", _) => return Some(match name {
            "theme" => json!({ "name": deckcraft_engine::model::theme::builtin_themes()[2].name }),
            "colors" => json!({ "colors": { "accent1": "#123456" } }),
            "fonts" => json!({ "major": "Georgia", "minor": "Arial" }),
            "variant" => json!({ "index": 1 }),
            "background" => [json!({ "color": "#EEEEFF", "all": r.n(2) == 0 }), json!({ "picture": PNG }), json!({ "style": 3 })][r.n(3)].clone(),
            "slideSize" => json!({ "preset": "standard", "scale": "ensureFit" }),
            "headerFooter" => json!({ "slideNumber": true, "footer": true, "footerText": "foot", "date": true }),
            "effects" => json!({ "name": first_name(&go(s, "design.themes", json!({}))["effectSchemes"]) }),
            "applyIdea" => { go(s, "slide.go", json!({ "index": 1 })); json!({ "id": first_name(&go(s, "design.ideas", json!({}))) }) }
            "browseTheme" => json!({ "name": "t.pptx", "data": pptx(&sample()) }),
            _ => return None,
        }),
        ("slide", "new") => return Some(json!({ "layout": (["title", "twoContent", "blank"][r.n(3)]), "at": r.n(4) })),
        ("slide", "layout") => return Some(json!({ "layout": (["twoContent", "blank", "comparison"][r.n(3)]) })),
        ("slide", "notes") => return Some(json!({ "text": "noted\nhere" })),
        ("slide", "fromOutline") => return Some(json!({ "text": "One\n\tpoint\nTwo" })),
        ("slide", "reuse") => return Some(json!({ "name": "o.pptx", "data": pptx(&sample()), "slides": [1, 2], "keepFormatting": r.n(2) == 0 })),
        ("slide", "move") => return Some(json!({ "from": r.n(4), "to": r.n(4) })),
        ("slide", "delete" | "duplicate" | "hide" | "rename" | "reset") => return Some(json!({ "index": r.n(4), "name": "named" })),
        ("show", "customShow") => return Some(json!({ "name": "Short", "slides": [0, 2] })),
        ("show", "setup") => return Some(json!({ "loop": true, "type": "kiosk" })),
        ("font", "replace") => { let i = new(s, "insert.textBox", json!({ "text": "x" })); go(s, "edit.select", json!({ "ids": [i] })); go(s, "format.font", json!({ "family": "Courier New" })); return Some(json!({ "from": "Courier New", "to": "Georgia" })); }
        ("text", "replace") => return Some(json!({ "text": "t", "with": "T" })),
        ("review", "spellingChange") => { let i = new(s, "insert.textBox", json!({ "text": "teh word" })); return Some(json!({ "shape": i, "word": "teh", "to": "the" })); }
        ("review", "accept" | "reject" | "revisions") => { go(s, "review.compare", json!({ "name": "o.pptx", "data": pptx(&changed()) })); return Some(json!({ "all": true })); }
        ("file", "properties") => return Some(json!({ "title": "Titled", "author": "Zoë" })),
        _ => {}
    }
    None
}
/// The first name (or id) in there, wherever it is.
fn first_name(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.get(1).or(a.first()).map(first_name).unwrap_or_default(),
        Value::Object(o) => ["id", "name"].iter().find_map(|k| o.get(*k)).or_else(|| o.values().find(|v| v.is_array())).map(first_name).unwrap_or_default(),
        _ => String::new(),
    }
}
fn id_of(v: &Value) -> u32 {
    id(v)
}
fn changed() -> Presentation {
    let mut s = session(&sample());
    go(&mut s, "slide.duplicate", json!({}));
    go(&mut s, "insert.textBox", json!({ "text": "added" }));
    doc(&s).clone()
}
fn pptx(d: &Presentation) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(deckcraft_engine::cmd::file::save_bytes(d, "pptx").unwrap())
}

fn wander(r: &mut Rng, s: &mut Session) {
    let d = s.active().unwrap();
    if d.selection.target != Default::default() && r.n(3) == 0 {
        let _ = s.execute("view.closeMaster", &json!({}));
    }
    if r.n(3) == 0 {
        let n = doc(s).slides.len();
        let _ = s.execute("slide.go", &json!({ "index": r.n(n) }));
    }
    if r.n(3) == 0 {
        let i = some_id(r, s);
        let _ = s.execute("edit.select", &json!({ "ids": [i] }));
    }
}
fn plan(r: &mut Rng, s: &mut Session, c: &CommandSpec) -> Value {
    wander(r, s);
    ready(r, s, c.id).unwrap_or_else(|| command(r, s, c.params))
}

fn said(e: Box<dyn std::any::Any + Send>) -> String {
    format!("panic: {}", e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default())
}
fn quietly<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(said)
}
fn env(k: &str, or: u64) -> u64 {
    std::env::var(k).ok().and_then(|s| s.parse().ok()).unwrap_or(or)
}

/// Every command DeckCraft has, by its own description, one at a time: the other person has the
/// same after it, after its undo and after its redo.
#[test]
fn every_command() {
    let base = sample();
    let only = std::env::var("ONLY").ok();
    let (mut ok, mut did, mut never) = (0, 0, Vec::new());
    let mut bad = Vec::new();
    let specs = deckcraft_engine::command_specs();
    for (i, c) in specs.iter().enumerate() {
        if elsewhere(c.id) || only.as_ref().is_some_and(|o| !c.id.contains(o.as_str())) {
            continue;
        }
        let (mut worked, mut why) = (false, String::new());
        for t in 0..6 {
            let mut p = room(2, &base);
            let mut r = Rng::new((i * 31 + t) as u64 + 1);
            let v = match quietly(|| plan(&mut r, &mut p[0].app, c)) { Ok(v) => v, Err(e) => { why = e; continue } };
            frame(&mut p[0]);
            let before = Deck::mark(&p[0].app);
            let start = canonical(doc(&p[0].app));
            if let Err(e) = quietly(|| p[0].app.execute(c.id, &v).map_err(|e| e.to_string())).and_then(|x| x) {
                why = format!("{v} {e}").chars().take(300).collect();
                continue;
            }
            worked = true;
            let wrong = quietly(|| {
                settle(&mut p);
                let two = |p: &[P]| differ(&canonical(doc(&p[0].app)), &canonical(doc(&p[1].app)), "");
                two(&p).map(|d| format!("done: {d}")).or_else(|| {
                    if Deck::mark(&p[0].app) <= before {
                        return None;
                    }
                    let done = canonical(doc(&p[0].app));
                    did += 1;
                    undo(&mut p[0]);
                    settle(&mut p);
                    if let Some(d) = two(&p) {
                        return Some(format!("undone: {d}"));
                    }
                    if let Some(d) = differ(&start, &canonical(doc(&p[0].app)), "") {
                        return Some(format!("undone is not as before: {d}"));
                    }
                    redo(&mut p[0]);
                    settle(&mut p);
                    two(&p).map(|d| format!("redone: {d}")).or_else(|| differ(&done, &canonical(doc(&p[0].app)), "").map(|d| format!("redone is not done: {d}")))
                })
            })
            .unwrap_or_else(Some);
            if let Some(w) = wrong {
                bad.push(format!("{} {}: {w}", c.id, v.to_string().chars().take(200).collect::<String>()));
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
fn at_once(seed: u64, base: &Presentation, look: bool) -> Result<(), String> {
    let specs: Vec<_> = deckcraft_engine::command_specs().iter().filter(|c| c.undoable && !elsewhere(c.id)).collect();
    let much = ["slide.new", "slide.delete", "slide.move", "slide.duplicate", "arrange.group", "arrange.ungroup", "table.insertRowAbove", "table.deleteRow", "table.insertColumnLeft", "table.deleteColumn", "table.merge", "edit.delete", "edit.paste", "arrange.sendToBack", "shape.move", "section.add", "section.remove", "design.theme", "master.deleteLayout", "slide.layout"];
    let much: Vec<_> = specs.iter().filter(|c| much.contains(&c.id)).copied().collect();
    let mut r = Rng::new(seed);
    let mut p = room(3, base);
    let mut log = Vec::new();
    for _ in 0..60 {
        let i = r.n(3);
        turn(&mut p[i]);
        match r.n(11) {
            0..=3 => {
                wander(&mut r, &mut p[i].app);
                if p[i].app.active().unwrap().selection.text.is_none() || r.n(3) == 0 {
                    let mut v = json!({ "id": some_id(&mut r, &p[i].app), "end": r.n(2) == 0 });
                    if let Some(s) = v["id"].as_u64().and_then(|i2| p[i].app.active().unwrap().shape(ShapeId(i2 as u32))) {
                        if let ShapeKind::Table(t) = &s.kind {
                            v["cell"] = json!([r.n(t.rows.len().max(1)), r.n(t.cols.len().max(1))]);
                        }
                    }
                    let _ = does(&mut p[i], "text.edit", v);
                }
                let v = if r.n(5) == 0 { ("text.delete", json!({ "dir": "backward" })) } else { ("text.insert", json!({ "text": (["a", "ž", "two words", "\n", "x\ny", "\u{b}"][r.n(6)]) })) };
                let ok = does(&mut p[i], v.0, v.1.clone()).is_ok();
                log.push(format!("{i} {} {} {ok}", v.0, v.1));
            }
            4..=7 => {
                let c = if r.n(2) == 0 { *r.pick(&specs) } else { *r.pick(&much) };
                let v = quietly(|| plan(&mut r, &mut p[i].app, c));
                frame(&mut p[i]);
                let Ok(v) = v else { continue };
                let at = format!("{}", p[i].app.active().unwrap().selection.slide);
                if quietly(|| p[i].app.execute(c.id, &v)).is_ok_and(|x| x.is_ok()) {
                    log.push(format!("{i} {} {} at {at}", c.id, v.to_string().chars().take(200).collect::<String>()));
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
            let there = canonical(doc(&afresh(&p[i], session(base))));
            if let Some(mut d) = differ(&canonical(doc(&p[i].app)), &there, "") {
                for s in &doc(&p[i].app).slides {
                    let (mut all, mut seen) = (Vec::new(), std::collections::HashSet::new());
                    fn walk(v: &[Shape], up: &str, out: &mut Vec<(u32, String)>) {
                        v.iter().for_each(|s| { out.push((s.id.0, format!("{up}/{}", s.name))); walk(s.children(), &format!("{up}/{}", s.id.0), out) });
                    }
                    walk(&s.shapes, "", &mut all);
                    for (n, at) in &all {
                        if !seen.insert(*n) {
                            d.push_str(&format!("\ntwice: {n} on {}: {at}", s.id.0));
                        }
                    }
                }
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
    let first = canonical(doc(&p[0].app));
    for (i, x) in p.iter().enumerate().skip(1) {
        if let Some(d) = differ(&first, &canonical(doc(&x.app)), "") {
            return Err(format!("seed {seed}: 0 and {i} differ at {d}\n{}", log.join("\n")));
        }
    }
    // and it is a presentation that saves and opens
    let b = deckcraft_engine::cmd::file::save_bytes(doc(&p[0].app), "pptx").map_err(|e| format!("seed {seed}: does not save: {e}"))?;
    let n = deckcraft_engine::cmd::file::open_presentation("a.pptx", &b).map_err(|e| format!("seed {seed}: does not open: {e}"))?.slides.len();
    (n == doc(&p[0].app).slides.len()).then_some(()).ok_or(format!("seed {seed}: {n} slides after it is saved"))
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

/// A big presentation: opening it, a keystroke, taking in another's.
#[test]
fn a_big_one_is_quick() {
    let mut s = Session::with_new();
    let words = "Some words in a line of it, about as long as one is.\n".repeat(8);
    for _ in 0..env("SLIDES", 200) {
        go(&mut s, "slide.new", json!({ "layout": "titleAndContent", "title": "A slide", "body": words }));
        for n in 0..10 {
            go(&mut s, "shape.insert", json!({ "preset": "rect", "rect": [n * 40, 400, 30, 30], "text": "x" }));
        }
    }
    let d = doc(&s).clone();
    let t = d.slides[5].shapes[1].id.0;
    let mut t0 = std::time::Instant::now();
    let mut said = Vec::new();
    let mut lap = |what: &str| {
        said.push(format!("{what} {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0));
        t0 = std::time::Instant::now();
    };
    let mut p = room(2, &d);
    lap("two open it");
    for x in &mut p {
        run(x, "slide.go", json!({ "index": 5 }));
        run(x, "text.edit", json!({ "id": t, "end": true }));
    }
    lap("both in a text");
    for _ in 0..20 {
        let _ = p[0].app.execute("text.insert", &json!({ "text": "a" }));
    }
    lap("20 keys by the app");
    for _ in 0..20 {
        run(&mut p[0], "text.insert", json!({ "text": "a" }));
    }
    lap("20 keys with the room");
    settle(&mut p);
    lap("taken in");
    for _ in 0..20 {
        run(&mut p[0], "text.insert", json!({ "text": "b" }));
        settle(&mut p);
    }
    lap("20 one after the other");
    run(&mut p[0], "slide.move", json!({ "from": 150, "to": 2 }));
    lap("a slide moved");
    settle(&mut p);
    lap("and taken in");
    same(&p, "big");
    println!("SPEED {} slides: {}", d.slides.len(), said.join(", "));
}
