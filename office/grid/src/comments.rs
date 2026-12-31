//! Comments made on osada's page of the file, put into the workbook (osada_sync::comments). A cell
//! has one: what is said to it later is an answer.

use std::sync::Arc;

use gridcraft_engine::core::CellRef;
use gridcraft_engine::model::{Comment, Workbook};
use osada_sync::comments::{each, Done, Op};

fn answer(c: &mut Comment, op: &Op) {
    if c.threaded {
        let said = (op.author().to_string(), op.text.clone());
        if c.replies.contains(&said) {
            return;
        }
        if !c.dates.is_empty() {
            c.dates.resize(c.replies.len() + 1, String::new());
            c.dates.push(op.date());
        }
        c.replies.push(said);
    } else {
        let t = op.answer("");
        if !c.text.contains(&t) {
            c.text.push_str(&t);
        }
    }
}

pub fn take(wb: &mut Workbook, ops: &[Op]) -> Vec<Done> {
    each(ops, |op| {
        let (sheet, cell) = match (op.kind.as_str(), &op.target) {
            ("add", _) => (op.at_str("sheet").to_string(), op.at_str("cell").to_string()),
            (_, Some(t)) => t.rsplit_once('!').map(|(s, c)| (s.to_string(), c.to_string()))?,
            _ => return None,
        };
        let at = CellRef::parse(&cell)?;
        let sh = Arc::make_mut(wb.sheets.iter_mut().find(|s| s.name == sheet)?);
        let key = Some(format!("{sheet}!{}", at.a1()));
        let have = sh.comments.get_mut(&at);
        match (op.kind.as_str(), have) {
            // put in before, and osada did not hear of it
            ("add", Some(c)) if c.author == op.author() && c.text.starts_with(&op.text) => key,
            ("add" | "reply", Some(c)) => {
                answer(c, op);
                key
            }
            ("add", None) => {
                sh.comments.insert(at, Comment { author: op.author().into(), text: op.text.clone(), replies: vec![], threaded: false, resolved: false, visible: false, dates: vec![], note_box: None });
                key
            }
            ("resolve" | "reopen", Some(c)) if c.threaded => {
                c.resolved = op.kind == "resolve";
                key
            }
            ("resolve" | "delete", Some(_)) => {
                sh.comments.remove(&at);
                None
            }
            ("reopen", Some(_)) => key,
            _ => None,
        }
    })
}
