//! DeckCraft in osada's rooms (`osada_sync::room`): opening, saving, the net going, checkouts.

use deckcraft_engine::cmd::file::{open_presentation, save_bytes};
use deckcraft_engine::model::{Presentation, Shape, ShapeKind};
use deckcraft_engine::{DocState, Session};
use osada_deck::{canonical, Deck};
use osada_testing::relay::World;
use osada_testing::{differ, Rng};
use serde_json::{json, Value};

type W = World<Deck>;

fn app() -> Session {
    Session::with_new()
}
fn doc(s: &Session) -> &Presentation {
    &s.active().unwrap().doc
}
fn go(s: &mut Session, id: &str, v: Value) -> Value {
    s.execute(id, &v).unwrap_or_else(|e| panic!("{id} {v}: {e}"))
}
fn bytes(s: &Session) -> Vec<u8> {
    save_bytes(doc(s), "pptx").unwrap()
}
/// A slide each, with a box of these words and a table with them.
fn pptx(slides: &[&str]) -> Vec<u8> {
    let mut s = app();
    let t = doc(&s).slides[0].shapes[0].id.0;
    go(&mut s, "text.set", json!({ "id": t, "text": "Title" }));
    for w in slides {
        go(&mut s, "slide.new", json!({ "layout": "blank" }));
        go(&mut s, "insert.textBox", json!({ "text": w, "rect": [50, 50, 400, 100] }));
        go(&mut s, "text.exit", json!({}));
    }
    bytes(&s)
}
/// Every slide's words: `Title / one / two`.
fn words(s: &Session) -> String {
    fn walk(v: &[Shape], out: &mut Vec<String>) {
        for s in v {
            let t = |b: &deckcraft_engine::model::text::TextBody| b.paragraphs.iter().map(|p| p.text()).filter(|t| !t.is_empty()).collect::<Vec<_>>();
            out.extend(s.text.iter().flat_map(t));
            if let ShapeKind::Table(x) = &s.kind {
                out.extend(x.rows.iter().flat_map(|r| &r.cells).flat_map(|c| t(&c.text)));
            }
            walk(s.children(), out);
        }
    }
    doc(s).slides.iter().map(|s| { let mut v = Vec::new(); walk(&s.shapes, &mut v); v.join(" ") }).collect::<Vec<_>>().join(" / ")
}
fn opened(b: &[u8]) -> Session {
    let mut s = Session::new();
    s.add_document(DocState::new(open_presentation("a.pptx", b).unwrap(), None, "a.pptx".into()));
    s
}
fn file(w: &W) -> String {
    words(&opened(&w.osada.file))
}
fn world(t: &[&str]) -> W {
    World::new("a.pptx", pptx(t), 5)
}
fn does(w: &mut W, i: usize, id: &str, v: Value) {
    w.does(i, |a| a.execute(id, &v)).unwrap_or_else(|e| panic!("{id} {v}: {e}"));
}
fn on(w: &mut W, i: usize, slide: usize) {
    does(w, i, "text.exit", json!({}));
    does(w, i, "slide.go", json!({ "index": slide }));
}
/// At the end of the slide's first text.
fn types(w: &mut W, i: usize, slide: usize, t: &str) {
    on(w, i, slide);
    let id = doc(&w.people[i].app).slides[slide].shapes.iter().find(|s| s.text.is_some()).unwrap().id.0;
    does(w, i, "text.edit", json!({ "id": id, "end": true }));
    does(w, i, "text.insert", json!({ "text": t }));
}
fn is(w: &mut W, i: usize, want: &str) {
    assert_eq!(words(&w.people[i].app), want, "person {i}\n{}", w.all_said());
}
/// The file as another program leaves it: `f` done to it.
fn outside(w: &mut W, f: impl FnOnce(&mut Session)) {
    let mut s = opened(&w.osada.file);
    f(&mut s);
    w.osada.write(bytes(&s));
}
fn adds(s: &mut Session, slide: usize, t: &str) {
    go(s, "slide.go", json!({ "index": slide }));
    let id = doc(s).slides[slide].shapes.iter().find(|s| s.text.is_some()).unwrap().id.0;
    go(s, "text.edit", json!({ "id": id, "end": true }));
    go(s, "text.insert", json!({ "text": t }));
}

#[test]
fn two_open_write_and_it_is_saved() {
    let mut w = world(&["one", "two"]);
    w.come(app(), true, None, None);
    w.come(app(), true, None, None);
    assert!(w.settle(), "{}", w.all_said());
    is(&mut w, 1, "Title / one / two");
    types(&mut w, 0, 1, " more");
    types(&mut w, 1, 2, " too");
    w.run(500);
    is(&mut w, 0, "Title / one more / two too");
    is(&mut w, 1, "Title / one more / two too");
    assert_eq!(w.people[0].said["unsaved"], true);
    assert!(w.settle(), "{}", w.all_said());
    assert_eq!(file(&w), "Title / one more / two too");
    assert_eq!(w.osada.saves, 1, "one of them saves");
    does(&mut w, 1, "slide.move", json!({ "from": 2, "to": 1 }));
    w.run(200);
    w.tell(1, osada_sync::room::In::Save);
    w.run(600);
    assert_eq!(file(&w), "Title / two too / one more");
    // the last one out leaves nothing behind
    w.settle();
    w.go(0);
    w.go(0);
    assert_eq!(w.osada.in_room(), 0);
    w.come(app(), true, None, None);
    assert!(w.settle());
    is(&mut w, 0, "Title / two too / one more");
}

#[test]
fn alone_without_a_net() {
    let mut w = world(&["one", "two"]);
    w.osada.shared = false;
    w.come(app(), true, None, None);
    w.settle();
    w.net(0, false);
    w.run(60_000);
    types(&mut w, 0, 1, " more");
    w.run(60_000);
    is(&mut w, 0, "Title / one more / two");
    assert_eq!(w.people[0].said["phase"], "offline");
    // the program ends, and begins again, still without
    let k = w.go(0).kept;
    assert!(k.is_some());
    w.come(app(), false, k, None);
    w.run(500);
    is(&mut w, 0, "Title / one more / two");
    does(&mut w, 0, "slide.duplicate", json!({ "index": 1 }));
    types(&mut w, 0, 2, " again");
    w.run(500);
    w.net(0, true);
    assert!(w.settle(), "{}", w.all_said());
    assert_eq!(file(&w), "Title / one more / one more again / two");
}

#[test]
fn without_a_net_and_the_file_changed_meanwhile() {
    let mut w = world(&["one", "two", "three"]);
    w.osada.shared = false;
    w.come(app(), true, None, None);
    w.settle();
    w.net(0, false);
    types(&mut w, 0, 1, " mine");
    w.run(3000);
    // from another device, and the room is gone: its slides have other ids
    outside(&mut w, |s| {
        go(s, "slide.new", json!({ "layout": "blank", "at": 1 }));
        go(s, "insert.textBox", json!({ "text": "new" }));
        go(s, "text.exit", json!({}));
        go(s, "slide.move", json!({ "from": 4, "to": 0 }));
        adds(s, 4, " theirs");
    });
    w.net(0, true);
    assert!(w.settle(), "{}", w.all_said());
    assert_eq!(file(&w), "three / Title / new / one mine / two theirs");
    is(&mut w, 0, "three / Title / new / one mine / two theirs");
}

#[test]
fn begun_without_a_net_from_a_copy_of_the_file() {
    let mut w = world(&["one", "two"]);
    w.osada.shared = false;
    let f = Some((w.osada.etag(), w.osada.file.clone()));
    w.come(app(), false, None, f);
    w.run(200);
    is(&mut w, 0, "Title / one / two");
    types(&mut w, 0, 2, " new");
    w.run(5000);
    w.net(0, true);
    assert!(w.settle(), "{}", w.all_said());
    assert_eq!(file(&w), "Title / one / two new");
}

#[test]
fn a_shared_one_waits_for_the_net() {
    let mut w = world(&["one"]);
    w.come(app(), true, None, None);
    w.come(app(), true, None, None);
    w.settle();
    w.net(0, false);
    types(&mut w, 0, 1, " in time");
    w.run(30_000);
    assert_eq!(w.people[0].said["write"], false, "{}", w.all_said());
    let _ = w.does(0, |a| a.execute("text.insert", &json!({ "text": " too late" })));
    w.run(100);
    is(&mut w, 0, "Title / one in time");
    types(&mut w, 1, 0, " other");
    w.net(0, true);
    assert!(w.settle(), "{}", w.all_said());
    assert_eq!(file(&w), "Title other / one in time");
    is(&mut w, 0, "Title other / one in time");
}

#[test]
fn somebody_writes_the_file_by_another_way() {
    let mut w = world(&["one", "two", "three"]);
    w.come(app(), true, None, None);
    w.come(app(), true, None, None);
    w.settle();
    types(&mut w, 0, 1, " room");
    w.settle();
    types(&mut w, 1, 2, " unsaved");
    w.run(100);
    outside(&mut w, |s| {
        adds(s, 3, " outside");
        go(s, "slide.new", json!({ "layout": "blank", "at": 4 }));
        go(s, "insert.textBox", json!({ "text": "theirs" }));
    });
    assert!(w.settle(), "{}", w.all_said());
    for i in 0..2 {
        is(&mut w, i, "Title / one room / two unsaved / three outside / theirs");
    }
    assert_eq!(file(&w), "Title / one room / two unsaved / three outside / theirs");
}

#[test]
fn who_may_only_read_changes_nothing() {
    let mut w = world(&["one"]);
    w.osada.readers = vec!["e2".into()];
    w.come(app(), true, None, None);
    w.come(app(), true, None, None);
    w.settle();
    let _ = w.does(1, |a| a.execute("slide.new", &json!({})));
    w.run(200);
    is(&mut w, 1, "Title / one");
    types(&mut w, 0, 1, " yes");
    w.settle();
    is(&mut w, 1, "Title / one yes");
    assert_eq!(w.people[1].said["write"], false);
}

/// Pictures go beside the updates.
#[test]
fn a_picture_comes_to_the_others() {
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFklEQVR4nGP8z8DAwMDAxMDAwMDAAAANHQEDasKb6QAAAABJRU5ErkJggg==";
    let mut w = world(&["one"]);
    w.come(app(), true, None, None);
    w.come(app(), true, None, None);
    w.settle();
    does(&mut w, 1, "insert.picture", json!({ "data": png, "name": "p.png" }));
    does(&mut w, 1, "design.background", json!({ "picture": png }));
    assert!(w.settle());
    w.run(500);
    assert_eq!(differ(&canonical(doc(&w.people[0].app)), &canonical(doc(&w.people[1].app)), ""), None);
    assert!(doc(&w.people[0].app).media.iter().any(|m| m.data.len() > 60));
    // a third one comes: it is in the file by now
    w.come(app(), true, None, None);
    assert!(w.settle());
    assert_eq!(differ(&canonical(doc(&w.people[0].app)), &canonical(doc(&w.people[2].app)), ""), None);
}

/// Everything at once: a bad net, people coming and going, osada starting again, the file written
/// by others, slides moved, put in and doubled. In the end everybody has the same, the file too,
/// and nothing anybody typed is lost.
#[test]
fn a_bad_day() {
    let rounds = std::env::var("ROUNDS").ok().and_then(|s| s.parse().ok()).unwrap_or(15);
    let first: u64 = std::env::var("SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    for seed in first..first + rounds {
        let mut r = Rng::new(seed);
        let mut w: W = World::new("a.pptx", pptx(&["one", "two", "three"]), seed);
        w.osada.shared = r.n(3) > 0;
        w.lossy = 8;
        w.slow = 400;
        for _ in 0..3 {
            w.come(app(), true, None, None);
        }
        w.run(3000);
        let mut typed = Vec::new();
        let mut log = Vec::new();
        for n in 0..60 {
            let i = r.n(w.people.len());
            let word = format!(" w{n}w");
            match r.n(17) {
                0 => { let on = !w.people[i].online; w.net(i, on); log.push(format!("{i} net {on}")); }
                1 if n % 3 == 0 => { w.restart(); log.push("restart".into()); }
                2 if w.people.len() > 2 && !w.people[i].room.pending() => { w.go(i); log.push(format!("{i} goes")); }
                3 if w.people.len() < 5 => { w.come(app(), true, None, None); log.push("one comes".into()); }
                4 if w.people[i].said["phase"] == "live" && w.does(i, |a| a.execute("edit.undo", &json!({}))).is_ok() => {
                    let back = w.does(i, |a| a.execute("edit.redo", &json!({}))).is_ok();
                    log.push(format!("{i} undo, and redo {back}"));
                }
                5 => {
                    let at = r.n(4);
                    outside(&mut w, |s| {
                        let k = doc(s).slides.iter().enumerate().filter(|s| s.1.shapes.iter().any(|x| x.text.is_some())).map(|s| s.0).collect::<Vec<_>>();
                        adds(s, k[at % k.len()], &word);
                    });
                    log.push(format!("outside{word} in {at}"));
                    typed.push(word);
                }
                6 if w.people[i].room.writable() => {
                    let at = r.n(5);
                    does(&mut w, i, "slide.new", json!({ "layout": "blank", "at": at }));
                    does(&mut w, i, "insert.textBox", json!({ "text": word.trim(), "rect": [50, 50, 300, 50] }));
                    log.push(format!("{i} puts a slide in at {at} with{word}"));
                    typed.push(word);
                }
                7 if w.people[i].room.writable() => {
                    let l = doc(&w.people[i].app).slides.len();
                    let (a, b) = (r.n(l), r.n(l));
                    does(&mut w, i, "slide.move", json!({ "from": a, "to": b }));
                    log.push(format!("{i} moves slide {a} to {b}"));
                }
                _ => {
                    if w.people[i].room.writable() {
                        let k = doc(&w.people[i].app).slides.iter().enumerate().filter(|s| s.1.shapes.iter().any(|x| x.text.is_some())).map(|s| s.0).collect::<Vec<_>>();
                        let at = k[r.n(k.len())];
                        types(&mut w, i, at, &word);
                        log.push(format!("{i} types{word} in {at}"));
                        typed.push(word);
                    }
                }
            }
            let ms = r.n(3000) as u64;
            w.run(ms);
        }
        for i in 0..w.people.len() {
            w.net(i, true);
        }
        let ok = w.settle();
        let tell = || format!("seed {seed}\n{}{}\n{}", w.all_said(), log.join("\n"), w.trace[w.trace.len().saturating_sub(300)..].iter().filter(|t| !t.contains("/at ")).cloned().collect::<Vec<_>>().join("\n"));
        assert!(ok, "never quiet: {}", tell());
        let t = words(&w.people[0].app);
        for c in &w.people {
            assert_eq!(words(&c.app), t, "{}", tell());
            assert_eq!(differ(&canonical(doc(&w.people[0].app)), &canonical(doc(&c.app)), ""), None, "{}", tell());
        }
        assert_eq!(file(&w), t, "the file; {}", tell());
        for x in &typed {
            assert_eq!(format!("{t} ").matches(&format!("{} ", x.trim())).count(), 1, "{x} in {t:?}; {}", tell());
        }
    }
}

#[test]
fn comments_that_waited() {
    use osada_sync::room::In;
    let mut w = world(&["one", "two"]);
    w.come(app(), true, None, None);
    w.come(app(), true, None, None);
    w.settle();
    let op = |id: &str, kind: &str, by: &str, text: &str, page: u32, target: Option<&str>| json!({ "id": id, "kind": kind, "by": by, "at": 1_709_210_096_000_u64, "text": text, "target": target, "anchor": { "page": page, "x": 25.4, "y": 50.8 } });
    let ops = json!([op("a", "add", "Cyril D", "why?", 2, None), op("b", "reply", "bob", "so", 0, Some("a")), op("c", "add", "bob", "x", 99, None), op("d", "resolve", "bob", "", 0, Some("a")), op("e", "delete", "bob", "", 0, Some("zz"))]);
    let mut key = None;
    for _ in 0..2 {
        // (the second time osada did not hear of it: nothing twice)
        w.tell(1, In::Comments(serde_json::from_value(ops.clone()).unwrap()));
        w.run(300);
        let done = std::mem::take(&mut w.people[1].commented);
        assert_eq!(done.iter().map(|d| d.1.is_some()).collect::<Vec<_>>(), [true, true, true, true, false]);
        key = done[0].1.clone();
        assert!(w.settle(), "{}", w.all_said());
        let f = opened(&w.osada.file);
        for s in [&f, &w.people[0].app, &w.people[1].app] {
            let c: Vec<_> = doc(s).slides.iter().map(|s| s.comments.iter().map(|c| format!("{} {} {} {} {} {} {:?}", c.author, c.initials, c.text, c.date, (c.x - 72.0).abs() < 0.2 && (c.y - 144.0).abs() < 0.2, c.resolved, c.replies.iter().map(|r| &r.text).collect::<Vec<_>>())).collect::<Vec<_>>()).collect();
            assert_eq!(c, [vec![], vec!["Cyril D CD why? 2024-02-29T12:34:56Z true true [\"so\"]".to_string()], vec!["bob B x 2024-02-29T12:34:56Z true false []".to_string()]]);
        }
    }
    w.tell(0, In::Comments(serde_json::from_value(json!([op("f", "delete", "bob", "", 0, key.as_deref())])).unwrap()));
    assert!(w.settle());
    assert_eq!(doc(&opened(&w.osada.file)).slides.iter().map(|s| s.comments.len()).collect::<Vec<_>>(), [0, 0, 1]);
}

/// `office/blank/`: what osada's "new…" makes.
#[test]
fn a_new_one() {
    let mut s = app();
    go(&mut s, "file.new", json!({}));
    let b = bytes(&s);
    osada_testing::blank("blank.pptx", &b);
    assert_eq!(doc(&opened(&b)).slides.len(), 1);
}

/// Written while somebody types: LibreOffice's file, in which slides and shapes have no names of
/// ours.
#[test]
fn typed_while_another_program_writes() {
    let mut w: W = World::new("a.pptx", include_bytes!("data/two.pptx").to_vec(), 5);
    w.come(app(), true, None, None);
    w.settle();
    types(&mut w, 0, 0, "MINE");
    assert!(w.settle(), "{}", w.all_said());
    assert_eq!(file(&w), "oneMINE / two");
    outside(&mut w, |s| adds(s, 1, " theirs"));
    does(&mut w, 0, "text.insert", json!({ "text": "MORE" }));
    assert!(w.settle(), "{}", w.all_said());
    is(&mut w, 0, "oneMINEMORE / two theirs");
    does(&mut w, 0, "text.insert", json!({ "text": "s" }));
    assert!(w.settle(), "{}", w.all_said());
    assert_eq!(file(&w), "oneMINEMOREs / two theirs");
}
