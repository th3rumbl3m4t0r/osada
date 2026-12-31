//! Comments made on osada's page of the file, put into the document (osada_sync::comments).

use std::collections::BTreeSet;

use osada_sync::comments::{each, find, keys, Done, Op};
use wordcraft_doc::para::OBJ;
use wordcraft_doc::{Block, Comment, Document, InlineObject, Paragraph, PartKind, Pos, StoryRef};
use wordcraft_engine::cmd::review::comment_list;
use wordcraft_engine::Session;

/// The document's comments in its order, each with its key.
fn known(s: &Session) -> Vec<(u32, String)> {
    let all: Vec<(u32, String, String)> = comment_list(s)
        .into_iter()
        .filter_map(|(id, _)| s.doc.comments.get(&id).map(|c| (id, c.author.clone(), s.doc.plain_text(StoryRef::Part(c.part)).trim_end_matches('\n').to_string())))
        .collect();
    let k = keys("k", all.iter().map(|(_, a, t)| (a.as_str(), t.as_str())));
    all.iter().map(|c| c.0).zip(k).collect()
}

/// `id` with what answers it, and what answers that.
fn thread(d: &Document, id: u32) -> BTreeSet<u32> {
    let mut all = BTreeSet::from([id]);
    loop {
        let more: Vec<u32> = d.comments.iter().filter(|(k, c)| !all.contains(k) && c.parent.is_some_and(|p| all.contains(&p))).map(|(k, _)| *k).collect();
        if more.is_empty() {
            return all;
        }
        all.extend(more);
    }
}

fn new(d: &mut Document, op: &Op, text: &str, parent: Option<u32>) -> Option<u32> {
    let blocks = text.split('\n').take(10_000).map(|l| std::sync::Arc::new(Block::Para(Paragraph::with_text(l.trim_end_matches('\r'), Default::default())))).collect();
    let part = d.try_add_part(PartKind::Comment, blocks).ok()?;
    let id = wordcraft_doc::free_id(d.comments.keys().next_back().copied(), d.comments.keys().copied(), 0)?;
    let date = op.date();
    d.comments.insert(id, Comment { author: op.author().into(), initials: op.initials(), date: date.clone(), date_utc: Some(date), parent, part, ..Default::default() });
    Some(id)
}

/// Around the words it is on; those are gone: at the beginning, with them in its text.
fn add(s: &mut Session, op: &Op) -> Option<u32> {
    let places: Vec<(StoryRef, _)> = s.doc.shown_stories().into_iter().flat_map(|st| s.doc.para_paths(st).into_iter().map(move |p| (st, p))).collect();
    let text: Vec<&str> = places.iter().map(|(st, p)| s.doc.para(*st, p).map_or("", |p| p.text.as_str())).collect();
    let (a, b, t) = match find(&text, op) {
        Some((n, a, b)) => {
            let at = |off| Pos { story: places[n].0, path: places[n].1.clone(), off };
            (at(a), at(b), op.text.clone())
        }
        None => {
            let p = s.doc.clamp(&Pos::body(0, 0));
            let q: String = op.at_str("quote").split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect();
            (p.clone(), p, if q.is_empty() { op.text.clone() } else { format!("“{q}” {}", op.text) })
        }
    };
    let id = new(&mut s.doc, op, &t, None)?;
    let props = Default::default();
    let ok = s.doc.insert_object(&b, InlineObject::CommentEnd { id }, &props).is_ok() && s.doc.insert_object(&a, InlineObject::CommentStart { id }, &props).is_ok();
    if !ok {
        log::warn!("osada: a comment has no place");
    }
    Some(id)
}

fn remove(d: &mut Document, ids: &BTreeSet<u32>) {
    let stories: Vec<StoryRef> = std::iter::once(StoryRef::Body).chain(d.parts.keys().map(|k| StoryRef::Part(*k))).collect();
    for st in stories {
        for path in d.para_paths(st) {
            let Some(p) = d.para(st, &path) else { continue };
            let offs: Vec<usize> = p
                .object_offsets()
                .into_iter()
                .filter(|o| matches!(p.object_at(*o), Some(InlineObject::CommentStart { id } | InlineObject::CommentEnd { id }) if ids.contains(id)))
                .collect();
            if offs.is_empty() {
                continue;
            }
            let Ok(p) = d.para_mut(st, &path) else { continue };
            for o in offs.into_iter().rev() {
                let _ = p.delete(o, o + OBJ.len_utf8());
            }
        }
    }
    for id in ids {
        if let Some(c) = d.comments.remove(id) {
            d.parts.remove(&c.part);
        }
    }
}

pub fn take(s: &mut Session, ops: &[Op]) -> Vec<Done> {
    let done = each(ops, |op| {
        let known_now = known(s);
        let key = |s: &Session, id: u32| known(s).into_iter().find(|k| k.0 == id).map(|k| k.1);
        // put in before, and osada did not hear of it
        let there = |s: &Session| s.doc.comments.iter().find(|(_, c)| c.author == op.author() && c.date == op.date()).map(|(id, _)| *id);
        let on = op.target.as_ref().and_then(|t| known_now.iter().find(|k| k.1 == *t)).map(|k| k.0);
        match (op.kind.as_str(), on) {
            ("add" | "reply", _) if there(s).is_some() => there(s).and_then(|id| key(s, id)),
            ("reply", Some(on)) => new(&mut s.doc, op, &op.text, Some(on)).and_then(|id| key(s, id)),
            // (what it answers is gone: it stays, on its own)
            ("add" | "reply", _) => add(s, op).and_then(|id| key(s, id)),
            ("resolve" | "reopen", Some(on)) => {
                for id in thread(&s.doc, on) {
                    if let Some(c) = s.doc.comments.get_mut(&id) {
                        c.resolved = op.kind == "resolve";
                    }
                }
                key(s, on)
            }
            ("delete", Some(on)) => {
                let ids = thread(&s.doc, on);
                remove(&mut s.doc, &ids);
                None
            }
            _ => None,
        }
    });
    s.sel.focus = s.doc.clamp(&s.sel.focus);
    s.sel.anchor = s.doc.clamp(&s.sel.anchor);
    s.note_body_replaced();
    s.touch();
    done
}
