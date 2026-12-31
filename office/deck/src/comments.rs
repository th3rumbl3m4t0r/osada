//! Comments made on osada's page of the file, put into the presentation (osada_sync::comments).

use std::sync::Arc;

use deckcraft_engine::model::{Comment, Presentation};
use osada_sync::comments::{each, first, keys, Done, Op};

/// Where each comment is, and its key.
fn known(p: &Presentation) -> Vec<(usize, usize, String)> {
    let all: Vec<(usize, usize, String, String)> = p
        .slides
        .iter()
        .enumerate()
        .flat_map(|(n, s)| s.comments.iter().enumerate().map(move |(i, c)| (n, i, format!("{}\u{1}{}", n + 1, c.author), first(&c.text).to_string())))
        .collect();
    let k = keys("s", all.iter().map(|(_, _, a, t)| (a.as_str(), t.as_str())));
    all.iter().map(|c| (c.0, c.1)).zip(k).map(|((n, i), k)| (n, i, k)).collect()
}

fn new(op: &Op) -> Comment {
    let pt = |k| op.at_num(k).clamp(0.0, 5_000.0) * 72.0 / 25.4;
    Comment { author: op.author().into(), initials: op.initials(), text: op.text.clone(), date: op.date(), x: pt("x"), y: pt("y"), ..Default::default() }
}

pub fn take(p: &mut Presentation, ops: &[Op]) -> Vec<Done> {
    each(ops, |op| {
        let there = |c: &Comment| c.author == op.author() && c.date == op.date() && c.text == op.text;
        if op.kind == "add" {
            let n = (op.at_num("page").max(1.0) as usize - 1).min(p.slides.len().checked_sub(1)?);
            let s = Arc::make_mut(&mut p.slides[n]);
            // (put in before, and osada did not hear of it)
            let i = s.comments.iter().position(there).unwrap_or_else(|| {
                s.comments.push(new(op));
                s.comments.len() - 1
            });
            return known(p).into_iter().find(|k| (k.0, k.1) == (n, i)).map(|k| k.2);
        }
        let (n, i, key) = known(p).into_iter().find(|k| Some(&k.2) == op.target.as_ref())?;
        let s = Arc::make_mut(&mut p.slides[n]);
        match op.kind.as_str() {
            "reply" => {
                if !s.comments[i].replies.iter().any(there) {
                    s.comments[i].replies.push(Comment { x: 0.0, y: 0.0, ..new(op) });
                }
            }
            "resolve" | "reopen" => s.comments[i].resolved = op.kind == "resolve",
            "delete" => {
                s.comments.remove(i);
                return None;
            }
            _ => return None,
        }
        Some(key)
    })
}
