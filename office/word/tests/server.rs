//! WordCraft in osada's rooms (`osada_sync::room`): opening, saving, the net going, checkouts.

use osada_testing::relay::World;
use osada_testing::{differ, Rng};
use osada_word::{canonical, Word};
use serde_json::json;
use wordcraft_engine::doc::{Block, Document, Pos};
use wordcraft_engine::{io, Selection, Session};

type W = World<Word>;

fn app() -> Session {
    Session::new(Document::new())
}
fn docx(text: &str) -> Vec<u8> {
    let mut s = app();
    s.run("document.setText", &json!({ "text": text })).unwrap();
    io::save_bytes("a.docx", &s.doc).unwrap()
}
fn text(d: &Document) -> String {
    d.body.iter().filter_map(|b| match &**b { Block::Para(p) => Some(p.text.clone()), _ => None }).collect::<Vec<_>>().join("\n")
}
fn file(w: &W) -> String {
    text(&io::open_bytes("a.docx", &w.osada.file).unwrap())
}
fn world(t: &str) -> W {
    World::new("a.docx", docx(t), 5)
}
fn types(w: &mut W, i: usize, block: usize, off: usize, t: &str) {
    w.does(i, |a| {
        a.sel = Selection::caret(a.doc.clamp(&Pos::body(block, off)));
        a.run("text.insert", &json!({ "text": t })).unwrap();
    });
}
fn is(w: &mut W, i: usize, want: &str) {
    assert_eq!(text(&w.people[i].app.doc), want, "person {i}\n{}", w.all_said());
}

#[test]
fn two_open_write_and_it_is_saved() {
    let mut w = world("one\ntwo");
    w.come(app(), true, None, None);
    w.come(app(), true, None, None);
    assert!(w.settle(), "{}", w.all_said());
    is(&mut w, 1, "one\ntwo");
    types(&mut w, 0, 0, 3, " A");
    types(&mut w, 1, 1, 3, " B");
    w.run(500);
    is(&mut w, 0, "one A\ntwo B");
    is(&mut w, 1, "one A\ntwo B");
    assert_eq!(w.people[0].said["unsaved"], true);
    assert!(w.settle(), "{}", w.all_said());
    assert_eq!(file(&w), "one A\ntwo B");
    assert_eq!(w.osada.saves, 1, "one of them saves");
    // the other says save: at once
    types(&mut w, 1, 0, 0, "C ");
    w.run(200);
    w.tell(1, osada_sync::room::In::Save);
    w.run(600);
    assert_eq!(file(&w), "C one A\ntwo B");
    // the last one out leaves nothing behind
    w.settle();
    w.go(0);
    w.go(0);
    assert_eq!(w.osada.in_room(), 0);
    w.come(app(), true, None, None);
    assert!(w.settle());
    is(&mut w, 0, "C one A\ntwo B");
}

#[test]
fn alone_without_a_net() {
    let mut w = world("one\ntwo");
    w.osada.shared = false;
    w.come(app(), true, None, None);
    w.settle();
    w.net(0, false);
    w.run(60_000);
    types(&mut w, 0, 0, 3, " more");
    w.run(60_000);
    is(&mut w, 0, "one more\ntwo");
    assert_eq!(w.people[0].said["phase"], "offline");
    // the program ends, and begins again, still without
    let k = w.go(0).kept;
    assert!(k.is_some());
    w.come(app(), false, k, None);
    w.run(500);
    is(&mut w, 0, "one more\ntwo");
    types(&mut w, 0, 1, 3, " too");
    w.run(500);
    w.net(0, true);
    assert!(w.settle(), "{}", w.all_said());
    assert_eq!(file(&w), "one more\ntwo too");
}

#[test]
fn without_a_net_and_the_file_changed_meanwhile() {
    let mut w = world("one\ntwo\nthree");
    w.osada.shared = false;
    w.come(app(), true, None, None);
    w.settle();
    w.net(0, false);
    types(&mut w, 0, 0, 3, " mine");
    w.run(3000);
    // from another device, and the room is gone
    let f = docx("one\ntwo\nthree theirs");
    w.osada.write(f);
    w.net(0, true);
    assert!(w.settle(), "{}", w.all_said());
    assert_eq!(file(&w), "one mine\ntwo\nthree theirs");
    is(&mut w, 0, "one mine\ntwo\nthree theirs");
}

#[test]
fn begun_without_a_net_from_a_copy_of_the_file() {
    let mut w = world("one\ntwo");
    w.osada.shared = false;
    let f = Some((w.osada.etag(), w.osada.file.clone()));
    w.come(app(), false, None, f);
    w.run(200);
    is(&mut w, 0, "one\ntwo");
    types(&mut w, 0, 1, 0, "new ");
    w.run(5000);
    w.net(0, true);
    assert!(w.settle(), "{}", w.all_said());
    assert_eq!(file(&w), "one\nnew two");
}

#[test]
fn a_shared_one_waits_for_the_net() {
    let mut w = world("one\ntwo");
    w.come(app(), true, None, None);
    w.come(app(), true, None, None);
    w.settle();
    w.net(0, false);
    types(&mut w, 0, 0, 3, " in time");
    w.run(30_000);
    assert_eq!(w.people[0].said["write"], false, "{}", w.all_said());
    types(&mut w, 0, 0, 0, "too late");
    w.run(100);
    is(&mut w, 0, "one in time\ntwo");
    types(&mut w, 1, 1, 3, " other");
    w.net(0, true);
    assert!(w.settle(), "{}", w.all_said());
    assert_eq!(file(&w), "one in time\ntwo other");
    is(&mut w, 0, "one in time\ntwo other");
}

#[test]
fn a_checked_out_one_goes_on() {
    let mut w = world("one\ntwo");
    w.osada.checkout = true;
    w.come(app(), true, None, None);
    w.settle();
    w.net(0, false);
    w.run(100_000);
    types(&mut w, 0, 0, 3, " away");
    w.run(100_000);
    is(&mut w, 0, "one away\ntwo");
    w.net(0, true);
    assert!(w.settle());
    assert_eq!(file(&w), "one away\ntwo");
}

#[test]
fn somebody_writes_the_file_by_another_way() {
    let mut w = world("one\ntwo\nthree");
    w.come(app(), true, None, None);
    w.come(app(), true, None, None);
    w.settle();
    types(&mut w, 0, 0, 3, " room");
    w.settle();
    types(&mut w, 1, 1, 3, " unsaved");
    w.run(100);
    let f = docx("one room\ntwo\nthree outside");
    w.osada.write(f);
    assert!(w.settle(), "{}", w.all_said());
    for i in 0..2 {
        is(&mut w, i, "one room\ntwo unsaved\nthree outside");
    }
    assert_eq!(file(&w), "one room\ntwo unsaved\nthree outside");
}

#[test]
fn who_may_only_read_changes_nothing() {
    let mut w = world("one");
    w.osada.readers = vec!["e2".into()];
    w.come(app(), true, None, None);
    w.come(app(), true, None, None);
    w.settle();
    types(&mut w, 1, 0, 0, "no ");
    w.run(200);
    is(&mut w, 1, "one");
    types(&mut w, 0, 0, 0, "yes ");
    w.settle();
    is(&mut w, 1, "yes one");
    assert_eq!(w.people[1].said["write"], false);
}

#[test]
fn a_locked_file_is_shown_and_comes_in_later() {
    let mut w = world("one");
    w.osada.lock = Some("eve".into());
    w.come(app(), true, None, None);
    w.run(2000);
    is(&mut w, 0, "one");
    assert_eq!((&w.people[0].said["phase"], &w.people[0].said["lock"]["by"]), (&json!("looking"), &json!("eve")));
    w.osada.lock = None;
    assert!(w.settle(), "{}", w.all_said());
    types(&mut w, 0, 0, 0, "now ");
    w.settle();
    assert_eq!(file(&w), "now one");
}

#[test]
fn osada_starts_again() {
    let mut w = world("one\ntwo");
    w.come(app(), true, None, None);
    w.come(app(), true, None, None);
    w.settle();
    types(&mut w, 0, 0, 3, " a");
    w.run(60);
    w.restart();
    types(&mut w, 1, 1, 3, " b");
    assert!(w.settle(), "{}", w.all_said());
    is(&mut w, 0, "one a\ntwo b");
    is(&mut w, 1, "one a\ntwo b");
    assert_eq!(file(&w), "one a\ntwo b");
}

/// Pictures go beside the updates.
#[test]
fn a_picture_comes_to_the_others() {
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFklEQVR4nGP8z8DAwMDAxMDAwMDAAAANHQEDasKb6QAAAABJRU5ErkJggg==";
    let mut w = world("one");
    w.come(app(), true, None, None);
    w.come(app(), true, None, None);
    w.settle();
    w.people[1].app.run("insert.picture", &json!({ "data": png, "width": 60 })).unwrap();
    assert!(w.settle());
    w.run(500);
    assert_eq!(differ(&canonical(&w.people[0].app.doc), &canonical(&w.people[1].app.doc), ""), None);
    assert_eq!(w.people[0].app.doc.media.len(), 1);
}

/// Everything at once: a bad net, people coming and going, osada starting again, the file written
/// by others. In the end everybody has the same, the file too, and nothing anybody typed is lost.
#[test]
fn a_bad_day() {
    let rounds = std::env::var("ROUNDS").ok().and_then(|s| s.parse().ok()).unwrap_or(15);
    let first: u64 = std::env::var("SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    for seed in first..first + rounds {
        let mut r = Rng::new(seed);
        let mut w: W = World::new("a.docx", docx("one\ntwo\nthree"), seed);
        w.osada.shared = r.n(3) > 0;
        w.lossy = 8;
        w.slow = 400;
        for _ in 0..3 {
            w.come(app(), true, None, None);
        }
        w.run(3000);
        let mut words = Vec::new();
        let mut log = Vec::new();
        for n in 0..60 {
            let i = r.n(w.people.len());
            match r.n(16) {
                0 => { let on = !w.people[i].online; w.net(i, on); log.push(format!("{i} net {on}")); }
                1 if n % 3 == 0 => { w.restart(); log.push("restart".into()); }
                2 if w.people.len() > 2 && !w.people[i].room.pending() => { w.go(i); log.push(format!("{i} goes")); }
                3 if w.people.len() < 5 => { w.come(app(), true, None, None); log.push("one comes".into()); }
                // (connected only: the words put back are new ones, which stay when somebody else took
                // the old ones away or moved them meanwhile)
                4 if w.people[i].said["phase"] == "live" && w.does(i, |a| a.undo()) => {
                    let back = w.does(i, |a| a.redo());
                    log.push(format!("{i} undo, and redo {back}"));
                }
                5 => {
                    // by another way: a word more at the end of what the file has
                    let mut s = app();
                    s.set_document(io::open_bytes("a.docx", &w.osada.file).unwrap());
                    let word = format!("w{n}w");
                    s.sel = Selection::caret(s.doc.clamp(&Pos::body(0, 0)));
                    s.run("text.insert", &json!({ "text": format!("{word} ") })).unwrap();
                    let f = io::save_bytes("a.docx", &s.doc).unwrap();
                    w.osada.write(f);
                    words.push(word.clone());
                    log.push(format!("outside {word}"));
                }
                _ => {
                    if w.people[i].room.writable() {
                        let word = format!("w{n}w");
                        let (b, o) = (r.n(4), r.n(30));
                        // where a word begins, so none is cut
                        let a = &w.people[i].app;
                        let p = a.doc.clamp(&Pos::body(b, o));
                        let o = a.doc.para_at(&p).map_or(0, |q| q.text[..p.off].rfind(' ').map_or(0, |x| x + 1));
                        types(&mut w, i, p.path.0[0] as usize, o, &format!("{word} "));
                        words.push(word.clone());
                        log.push(format!("{i} types {word}"));
                    }
                }
            }
            let ms = r.n(3000) as u64;
            for _ in 0..ms / 20 {
                w.frame();
                for (i, c) in w.people.iter().enumerate() {
                    let t = text(&c.app.doc);
                    if let Some(x) = words.iter().find(|x| t.matches(x.as_str()).count() > 1) {
                        let n = w.trace.len().saturating_sub(40);
                        panic!("seed {seed}, at {}: {x} is twice at {i}: {t:?}\n{}\n{}\n{}", w.now, w.all_said(), log.join("\n"), w.trace[n..].join("\n"));
                    }
                }
            }
        }
        for i in 0..w.people.len() {
            w.net(i, true);
        }
        let ok = w.settle();
        let tell = || format!("seed {seed}\n{}{}\n{}", w.all_said(), log.join("\n"), w.trace[w.trace.len().saturating_sub(400)..].iter().filter(|t| !t.contains("/at ")).cloned().collect::<Vec<_>>().join("\n"));
        assert!(ok, "never quiet: {}", tell());
        let t = text(&w.people[0].app.doc);
        for c in &w.people {
            assert_eq!(text(&c.app.doc), t, "{}", tell());
        }
        assert_eq!(file(&w), t, "the file; {}", tell());
        for x in &words {
            assert_eq!(t.matches(x.as_str()).count(), 1, "{x} in {t:?}; {}", tell());
        }
    }
}

#[test]
fn comments_that_waited() {
    use osada_sync::room::In;
    let mut w = world("one\ntwo cats\nthree");
    w.come(app(), true, None, None);
    w.come(app(), true, None, None);
    w.settle();
    let op = |v| serde_json::from_value(v).unwrap();
    let ops: Vec<osada_sync::comments::Op> = vec![
        op(json!({ "id": "a", "kind": "add", "by": "cyril", "name": "Cyril D", "at": 1_709_210_096_000_u64, "text": "why\ntwo?", "anchor": { "page": 1, "quote": "cats" } })),
        op(json!({ "id": "b", "kind": "reply", "by": "bob", "at": 1_709_210_097_000_u64, "text": "so", "target": "a" })),
        op(json!({ "id": "c", "kind": "add", "by": "bob", "at": 1_709_210_098_000_u64, "text": "gone", "anchor": { "quote": "dogs" } })),
        op(json!({ "id": "d", "kind": "resolve", "by": "bob", "at": 1_709_210_099_000_u64, "target": "nothing" })),
        op(json!({ "id": "e", "kind": "resolve", "by": "bob", "at": 1_709_210_099_000_u64, "target": "a" })),
    ];
    w.tell(1, In::Comments(ops.clone()));
    w.run(300);
    let done = std::mem::take(&mut w.people[1].commented);
    assert_eq!(done.iter().map(|d| (d.0.as_str(), d.1.is_some())).collect::<Vec<_>>(), [("a", true), ("b", true), ("c", true), ("d", false), ("e", true)]);
    assert_eq!(done[0].1, done[4].1);
    assert!(w.settle(), "{}", w.all_said());
    let f = io::open_bytes("a.docx", &w.osada.file).unwrap();
    for d in [&f, &w.people[0].app.doc, &w.people[1].app.doc] {
        let c: Vec<_> = d.comments.values().map(|c| (c.author.as_str(), c.initials.as_str(), d.plain_text(wordcraft_engine::doc::StoryRef::Part(c.part)), c.parent.is_some(), c.resolved)).collect();
        assert_eq!(c, [("Cyril D", "CD", "why\ntwo?".into(), false, true), ("bob", "B", "so".into(), true, true), ("bob", "B", "\u{201c}dogs\u{201d} gone".into(), false, false)]);
        assert_eq!(d.comments.values().next().unwrap().date, "2024-02-29T12:34:56Z");
    }
    assert!(text(&f).contains("two \u{fffc}cats"), "{:?}", text(&f));
    // once more (osada did not hear of it): nothing twice; nor is it the person's to undo
    w.tell(1, In::Comments(ops[..3].to_vec()));
    w.run(300);
    assert_eq!(w.people[1].commented[..], done[..3]);
    w.does(1, |a| drop(a.run("edit.undo", &json!({}))));
    w.settle();
    assert_eq!(w.people[0].app.doc.comments.len(), 3);
    let gone = json!([{ "id": "f", "kind": "delete", "by": "bob", "at": 1, "target": done[0].1 }]);
    w.tell(0, In::Comments(serde_json::from_value(gone).unwrap()));
    assert!(w.settle());
    let f = io::open_bytes("a.docx", &w.osada.file).unwrap();
    assert_eq!(f.comments.len(), 1);
    assert_eq!(text(&f).matches('\u{fffc}').count(), 2);
}

/// `office/blank/`: what osada's "new…" makes. (`BLANK=1`, when an app is updated.)
#[test]
fn a_new_one() {
    let mut s = app();
    s.run("file.new", &json!({})).unwrap();
    let b = io::save_bytes("a.docx", &s.doc).unwrap();
    osada_testing::blank("blank.docx", &b);
    assert_eq!(text(&io::open_bytes("a.docx", &b).unwrap()), "");
}
