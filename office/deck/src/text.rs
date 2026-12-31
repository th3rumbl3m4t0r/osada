//! A text body as one text (`osada_sync::rich`): a break and a field are a character each, a
//! paragraph's end one that carries the paragraph's properties.

use std::collections::BTreeMap;
use std::sync::Arc;

use deckcraft_engine::model::text::{ParaProps, Paragraph, Run, RunKind, RunProps, TextBody};
use osada_sync::rich::{plain, Attrs, Rich, OBJ, PARA};
use osada_sync::rows::{fields, lenient, Fields};
use serde_json::{json, Value};

const BREAK: char = '\u{b}';

fn put(m: &mut BTreeMap<String, Value>, prefix: &str, f: Fields) {
    m.extend(f.into_iter().map(|(k, v)| (format!("{prefix}{k}"), v)));
}
fn get<T: serde::de::DeserializeOwned + Default>(a: &Attrs, prefix: &str) -> T {
    let f: Fields = a.iter().filter_map(|(k, v)| Some((k.strip_prefix(prefix)?.to_string(), v.clone()))).collect();
    if f.is_empty() {
        return T::default();
    }
    lenient(f).unwrap_or_default()
}
/// What an attribute-less character has: none are written then.
fn attrs(m: BTreeMap<String, Value>) -> Attrs {
    Arc::new(m)
}

pub fn rich(b: &TextBody) -> Rich {
    let mut out = Rich::default();
    for p in &b.paragraphs {
        for r in &p.runs {
            let mut m = BTreeMap::new();
            if r.props != RunProps::default() {
                put(&mut m, "c/", fields(&r.props));
            }
            match &r.kind {
                RunKind::Text => out.push(&r.text.chars().map(plain).collect::<String>(), &attrs(m)),
                RunKind::Break => {
                    m.insert("o".into(), json!("br"));
                    out.push(&BREAK.to_string(), &attrs(m));
                }
                k => {
                    let mut f = fields(k);
                    f.insert("text".into(), json!(r.text));
                    m.insert("o".into(), json!(f));
                    out.push(&OBJ.to_string(), &attrs(m));
                }
            }
        }
        let mut m = BTreeMap::new();
        if p.level != 0 {
            m.insert("pl".into(), json!(p.level));
        }
        if p.props != ParaProps::default() {
            put(&mut m, "p/", fields(&p.props));
        }
        if p.def_props != RunProps::default() {
            put(&mut m, "pd/", fields(&p.def_props));
        }
        if p.end_props != RunProps::default() {
            put(&mut m, "pe/", fields(&p.end_props));
        }
        out.push(&PARA.to_string(), &attrs(m));
    }
    out
}

/// The paragraphs of a text. One whose end is not there (two people's changes met) is one all the
/// same.
pub fn paragraphs(r: &Rich) -> Vec<Paragraph> {
    let mut out = Vec::new();
    let mut p = Paragraph::default();
    let mut any = false;
    for (s, a) in &r.spans {
        let props: RunProps = get(a, "c/");
        let mut text = String::new();
        for c in s.chars() {
            match c {
                PARA => {
                    word(&mut p, &mut text, &props);
                    p.level = a.get("pl").and_then(Value::as_u64).unwrap_or(0).min(8) as u8;
                    p.props = get(a, "p/");
                    p.def_props = get(a, "pd/");
                    p.end_props = get(a, "pe/");
                    out.push(std::mem::take(&mut p));
                    any = false;
                    continue;
                }
                BREAK if a.get("o").is_some() => {
                    word(&mut p, &mut text, &props);
                    p.runs.push(Run { text: String::new(), props: props.clone(), kind: RunKind::Break });
                }
                OBJ if a.get("o").is_some_and(Value::is_object) => {
                    word(&mut p, &mut text, &props);
                    let mut o: Fields = a.get("o").and_then(|o| serde_json::from_value(o.clone()).ok()).unwrap_or_default();
                    let text = o.remove("text").and_then(|t| t.as_str().map(str::to_string)).unwrap_or_default();
                    let kind = serde_json::from_value(json!(o)).unwrap_or(RunKind::Text);
                    p.runs.push(Run { text, props: props.clone(), kind });
                }
                c => text.push(c),
            }
            any = true;
        }
        word(&mut p, &mut text, &props);
    }
    if any {
        out.push(p);
    }
    out
}

fn word(p: &mut Paragraph, t: &mut String, props: &RunProps) {
    if !t.is_empty() {
        p.runs.push(Run { text: std::mem::take(t), props: props.clone(), kind: RunKind::Text });
    }
}

/// Characters a run is in the text: a field one, whatever it shows.
fn width(r: &Run) -> usize {
    match r.kind {
        RunKind::Text => r.char_len(),
        _ => 1,
    }
}

/// Where in the text a place of the app's is.
pub fn index(b: &TextBody, (para, ch): (usize, usize)) -> usize {
    let mut at = 0;
    for (i, p) in b.paragraphs.iter().enumerate() {
        if i < para {
            at += p.runs.iter().map(width).sum::<usize>() + 1;
            continue;
        }
        let mut left = ch;
        for r in &p.runs {
            let n = r.char_len();
            if left < n {
                return at + if width(r) == n { left } else { 0 };
            }
            left -= n;
            at += width(r);
        }
        return at;
    }
    at
}

/// The app's place of a character of the text.
pub fn pos(b: &TextBody, mut at: usize) -> (usize, usize) {
    for (i, p) in b.paragraphs.iter().enumerate() {
        let n: usize = p.runs.iter().map(width).sum();
        if at > n && i + 1 < b.paragraphs.len() {
            at -= n + 1;
            continue;
        }
        let mut ch = 0;
        for r in &p.runs {
            let w = width(r);
            if at < w {
                return (i, ch + if w == r.char_len() { at } else { 0 });
            }
            at -= w;
            ch += r.char_len();
        }
        return (i, ch);
    }
    (0, 0)
}

/// The same text written one way: equal runs next to each other are one.
pub fn normal(b: &mut TextBody) {
    b.paragraphs.iter_mut().for_each(Paragraph::normalize);
}
