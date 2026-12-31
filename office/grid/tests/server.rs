//! GridCraft in osada's rooms (`osada_sync::room`): opening, saving, the net going, checkouts.

use gridcraft_engine::core::CellRef;
use gridcraft_engine::{io, Session};
use osada_grid::{canonical, Grid};
use osada_testing::relay::World;
use osada_testing::{differ, Rng};
use serde_json::json;

type W = World<Grid>;

fn app() -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s
}
/// Words down column A, each cell's words apart from the others'.
fn xlsx(words: &[&str]) -> Vec<u8> {
    let mut s = app();
    let v: Vec<_> = words.iter().map(|w| [w]).collect();
    s.run("range.setValues", json!({ "range": "A1", "values": v })).unwrap();
    io::save_bytes(&s.active().unwrap().wb, "a.xlsx").unwrap()
}
/// Everything written in the first sheet: `A1 one, B2 two`.
fn words(s: &Session) -> String {
    let w = &s.active().unwrap().wb;
    w.sheets[0].cells.iter().filter(|c| !c.1.value.is_empty()).map(|(c, x)| format!("{} {}", c.a1(), x.value.to_text().unwrap())).collect::<Vec<_>>().join(", ")
}
fn opened(b: &[u8]) -> Session {
    let mut s = app();
    s.active_mut().unwrap().wb = std::sync::Arc::new(io::open_bytes("a.xlsx", b).unwrap().0);
    s
}
fn file(w: &W) -> String {
    words(&opened(&w.osada.file))
}
fn world(t: &[&str]) -> W {
    World::new("a.xlsx", xlsx(t), 5)
}
fn does(w: &mut W, i: usize, id: &str, v: serde_json::Value) {
    w.does(i, |a| a.run(id, v.clone())).unwrap_or_else(|e| panic!("{id} {v}: {e}"));
}
fn types(w: &mut W, i: usize, cell: &str, t: &str) {
    does(w, i, "cell.set", json!({ "cell": cell, "input": t }));
}
fn is(w: &mut W, i: usize, want: &str) {
    assert_eq!(words(&w.people[i].app), want, "person {i}\n{}", w.all_said());
}

#[test]
fn two_open_write_and_it_is_saved() {
    let mut w = world(&["one", "two"]);
    w.come(app(), true, None, None);
    w.come(app(), true, None, None);
    assert!(w.settle(), "{}", w.all_said());
    is(&mut w, 1, "A1 one, A2 two");
    types(&mut w, 0, "B1", "4");
    types(&mut w, 1, "B2", "=B1*2");
    w.run(500);
    is(&mut w, 0, "A1 one, B1 4, A2 two, B2 8");
    is(&mut w, 1, "A1 one, B1 4, A2 two, B2 8");
    assert_eq!(w.people[0].said["unsaved"], true);
    assert!(w.settle(), "{}", w.all_said());
    assert_eq!(file(&w), "A1 one, B1 4, A2 two, B2 8");
    assert_eq!(w.osada.saves, 1, "one of them saves");
    does(&mut w, 1, "home.insertRows", json!({ "rows": "1:1" }));
    w.run(200);
    w.tell(1, osada_sync::room::In::Save);
    w.run(600);
    assert_eq!(file(&w), "A2 one, B2 4, A3 two, B3 8");
    // the last one out leaves nothing behind
    w.settle();
    w.go(0);
    w.go(0);
    assert_eq!(w.osada.in_room(), 0);
    w.come(app(), true, None, None);
    assert!(w.settle());
    is(&mut w, 0, "A2 one, B2 4, A3 two, B3 8");
}

#[test]
fn alone_without_a_net() {
    let mut w = world(&["one", "two"]);
    w.osada.shared = false;
    w.come(app(), true, None, None);
    w.settle();
    w.net(0, false);
    w.run(60_000);
    types(&mut w, 0, "B1", "more");
    w.run(60_000);
    is(&mut w, 0, "A1 one, B1 more, A2 two");
    assert_eq!(w.people[0].said["phase"], "offline");
    // the program ends, and begins again, still without
    let k = w.go(0).kept;
    assert!(k.is_some());
    w.come(app(), false, k, None);
    w.run(500);
    is(&mut w, 0, "A1 one, B1 more, A2 two");
    does(&mut w, 0, "home.insertRows", json!({ "rows": "2:2" }));
    types(&mut w, 0, "C1", "too");
    w.run(500);
    w.net(0, true);
    assert!(w.settle(), "{}", w.all_said());
    assert_eq!(file(&w), "A1 one, B1 more, C1 too, A3 two");
}

#[test]
fn without_a_net_and_the_file_changed_meanwhile() {
    let mut w = world(&["one", "two", "three"]);
    w.osada.shared = false;
    w.come(app(), true, None, None);
    w.settle();
    w.net(0, false);
    types(&mut w, 0, "B1", "mine");
    does(&mut w, 0, "home.bold", json!({ "range": "A2", "on": true }));
    w.run(3000);
    // from another device, and the room is gone: it has other styles too, by the same numbers
    let mut s = opened(&w.osada.file);
    s.run("home.italic", json!({ "range": "A3", "on": true })).unwrap();
    s.run("cell.set", json!({ "cell": "B3", "input": "theirs" })).unwrap();
    w.osada.write(io::save_bytes(&s.active().unwrap().wb, "a.xlsx").unwrap());
    w.net(0, true);
    assert!(w.settle(), "{}", w.all_said());
    assert_eq!(file(&w), "A1 one, B1 mine, A2 two, A3 three, B3 theirs");
    is(&mut w, 0, "A1 one, B1 mine, A2 two, A3 three, B3 theirs");
    let b = w.people[0].app.active().unwrap().wb.clone();
    let font = |r, c| b.styles.get(b.sheets[0].style_id(CellRef::new(r, c))).font.clone();
    assert!(font(1, 0).bold && !font(1, 0).italic && font(2, 0).italic && !font(2, 0).bold);
}

#[test]
fn begun_without_a_net_from_a_copy_of_the_file() {
    let mut w = world(&["one", "two"]);
    w.osada.shared = false;
    let f = Some((w.osada.etag(), w.osada.file.clone()));
    w.come(app(), false, None, f);
    w.run(200);
    is(&mut w, 0, "A1 one, A2 two");
    types(&mut w, 0, "A2", "new");
    w.run(5000);
    w.net(0, true);
    assert!(w.settle(), "{}", w.all_said());
    assert_eq!(file(&w), "A1 one, A2 new");
}

#[test]
fn a_shared_one_waits_for_the_net() {
    let mut w = world(&["one"]);
    w.come(app(), true, None, None);
    w.come(app(), true, None, None);
    w.settle();
    w.net(0, false);
    types(&mut w, 0, "B1", "in time");
    w.run(30_000);
    assert_eq!(w.people[0].said["write"], false, "{}", w.all_said());
    assert!(w.does(0, |a| a.run("cell.set", json!({ "cell": "C1", "input": "too late" }))).is_err() || { w.run(100); true });
    is(&mut w, 0, "A1 one, B1 in time");
    types(&mut w, 1, "A2", "other");
    w.net(0, true);
    assert!(w.settle(), "{}", w.all_said());
    assert_eq!(file(&w), "A1 one, B1 in time, A2 other");
    is(&mut w, 0, "A1 one, B1 in time, A2 other");
}

#[test]
fn somebody_writes_the_file_by_another_way() {
    let mut w = world(&["one", "two", "three"]);
    w.come(app(), true, None, None);
    w.come(app(), true, None, None);
    w.settle();
    types(&mut w, 0, "B1", "room");
    w.settle();
    types(&mut w, 1, "B2", "unsaved");
    w.run(100);
    let mut s = opened(&w.osada.file);
    s.run("cell.set", json!({ "cell": "A3", "input": "outside" })).unwrap();
    s.run("home.insertSheet", json!({ "name": "Theirs" })).unwrap();
    w.osada.write(io::save_bytes(&s.active().unwrap().wb, "a.xlsx").unwrap());
    assert!(w.settle(), "{}", w.all_said());
    for i in 0..2 {
        is(&mut w, i, "A1 one, B1 room, A2 two, B2 unsaved, A3 outside");
        assert_eq!(w.people[i].app.active().unwrap().wb.sheets[1].name, "Theirs");
    }
    assert_eq!(file(&w), "A1 one, B1 room, A2 two, B2 unsaved, A3 outside");
}

#[test]
fn who_may_only_read_changes_nothing() {
    let mut w = world(&["one"]);
    w.osada.readers = vec!["e2".into()];
    w.come(app(), true, None, None);
    w.come(app(), true, None, None);
    w.settle();
    let _ = w.does(1, |a| a.run("cell.set", json!({ "cell": "A1", "input": "no" })));
    w.run(200);
    is(&mut w, 1, "A1 one");
    types(&mut w, 0, "A1", "yes");
    w.settle();
    is(&mut w, 1, "A1 yes");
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
    does(&mut w, 1, "insert.picture", json!({ "base64": png, "at": "B2" }));
    does(&mut w, 1, "insert.picture", json!({ "base64": png, "at": "C2", "placement": "cell" }));
    assert!(w.settle());
    w.run(500);
    let wb = |i: usize| w.people[i].app.active().unwrap().wb.clone();
    assert_eq!(differ(&canonical(&wb(0)), &canonical(&wb(1)), ""), None);
    assert!(wb(0).sheets[0].images[0].data.len() > 60);
}

/// Everything at once: a bad net, people coming and going, osada starting again, the file written
/// by others, rows put in and taken out. In the end everybody has the same, the file too, and
/// nothing anybody typed is lost.
#[test]
fn a_bad_day() {
    let rounds = std::env::var("ROUNDS").ok().and_then(|s| s.parse().ok()).unwrap_or(15);
    let first: u64 = std::env::var("SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    for seed in first..first + rounds {
        let mut r = Rng::new(seed);
        let mut w: W = World::new("a.xlsx", xlsx(&["one", "two", "three"]), seed);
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
            // each word has a cell of its own, by a column nobody else writes in
            let col = |n: usize| CellRef::new(0, 1 + n as u32).a1().trim_end_matches('1').to_string();
            match r.n(16) {
                0 => { let on = !w.people[i].online; w.net(i, on); log.push(format!("{i} net {on}")); }
                1 if n % 3 == 0 => { w.restart(); log.push("restart".into()); }
                2 if w.people.len() > 2 && !w.people[i].room.pending() => { w.go(i); log.push(format!("{i} goes")); }
                3 if w.people.len() < 5 => { w.come(app(), true, None, None); log.push("one comes".into()); }
                4 if w.people[i].said["phase"] == "live" && w.does(i, |a| a.run("edit.undo", json!({}))).is_ok() => {
                    let back = w.does(i, |a| a.run("edit.redo", json!({}))).is_ok();
                    log.push(format!("{i} undo, and redo {back}"));
                }
                5 => {
                    // by another way
                    let mut s = opened(&w.osada.file);
                    let word = format!("w{n}w");
                    s.run("cell.set", json!({ "cell": format!("{}{}", col(n), 1 + r.n(3)), "input": word })).unwrap();
                    w.osada.write(io::save_bytes(&s.active().unwrap().wb, "a.xlsx").unwrap());
                    log.push(format!("outside {word}"));
                    typed.push(word);
                }
                6 if w.people[i].room.writable() => {
                    let at = 1 + r.n(5);
                    does(&mut w, i, "home.insertRows", json!({ "rows": format!("{at}:{at}") }));
                    log.push(format!("{i} puts a row in at {at}"));
                }
                _ => {
                    if w.people[i].room.writable() {
                        let word = format!("w{n}w");
                        let cell = format!("{}{}", col(n), 1 + r.n(8));
                        types(&mut w, i, &cell, &word);
                        log.push(format!("{i} types {word} in {cell}"));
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
        }
        assert_eq!(file(&w), t, "the file; {}", tell());
        for x in &typed {
            assert_eq!(t.matches(x.as_str()).count(), 1, "{x} in {t:?}; {}", tell());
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
    does(&mut w, 0, "review.newComment", json!({ "cell": "C1", "text": "hm", "author": "Ann" }));
    w.settle();
    let sheet = w.people[0].app.active().unwrap().wb.sheets[0].name.clone();
    let op = |id: &str, kind: &str, by: &str, text: &str, cell: &str, target: &str| json!({ "id": id, "kind": kind, "by": by, "at": 1_709_210_096_000_u64, "text": text, "target": (!target.is_empty()).then_some(target), "anchor": { "sheet": sheet, "cell": cell } });
    let ops = json!([
        op("a", "add", "cyril", "why?", "B2", ""), op("b", "reply", "bob", "so", "", "a"), op("c", "reply", "bob", "oh", "", &format!("{sheet}!C1")),
        op("d", "resolve", "bob", "", "", &format!("{sheet}!C1")), op("e", "add", "bob", "x", "nowhere", ""),
    ]);
    for _ in 0..2 {
        // (the second time osada did not hear of it: nothing twice)
        w.tell(1, In::Comments(serde_json::from_value(ops.clone()).unwrap()));
        w.run(300);
        let done: Vec<_> = std::mem::take(&mut w.people[1].commented).into_iter().map(|d| d.1.map(|k| k.rsplit('!').next().unwrap().to_string()).unwrap_or_default()).collect();
        assert_eq!(done, ["B2", "B2", "C1", "C1", ""]);
        assert!(w.settle(), "{}", w.all_said());
        let f = opened(&w.osada.file);
        for s in [&f, &w.people[0].app, &w.people[1].app] {
            let c: Vec<_> = s.active().unwrap().wb.sheets[0].comments.iter().map(|(at, c)| (at.a1(), c.author.as_str(), c.text.as_str(), c.threaded, c.resolved, c.replies.len())).collect();
            assert_eq!(c, [("C1".into(), "Ann", "hm", true, true, 1), ("B2".into(), "cyril", "why?\n— bob: so", false, false, 0)]);
        }
    }
    w.tell(0, In::Comments(serde_json::from_value(json!([op("f", "delete", "bob", "", "", &format!("{sheet}!B2"))])).unwrap()));
    assert!(w.settle());
    assert_eq!(opened(&w.osada.file).active().unwrap().wb.sheets[0].comments.len(), 1);
}

/// `office/blank/`: what osada's "new…" makes.
#[test]
fn a_new_one() {
    let b = io::save_bytes(&app().active().unwrap().wb, "a.xlsx").unwrap();
    osada_testing::blank("blank.xlsx", &b);
    assert_eq!(words(&opened(&b)), "");
}
