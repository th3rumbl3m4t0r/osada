//! Several people in one document, without a network: what the apps' own tests drive (every command
//! an app has, by its own description of its parameters).

pub mod relay;

use osada_sync::live::{Live, Model};
use serde_json::{json, Map, Value};

pub struct Rng(pub u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn n(&mut self, m: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 8) % m.max(1) as u64) as usize
    }
    pub fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[self.n(v.len())]
    }
}

pub struct Person<M: Model> {
    pub app: M::App,
    pub live: Live<M>,
    /// What came from the others and wasn't taken in yet.
    pub inbox: Vec<Vec<u8>>,
}

/// The files of that kind under $CORPUS.
pub fn corpus(ext: &str) -> Vec<std::path::PathBuf> {
    let mut todo: Vec<std::path::PathBuf> = std::env::var_os("CORPUS").into_iter().map(Into::into).collect();
    let mut out = Vec::new();
    while let Some(d) = todo.pop() {
        for p in std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()) {
            if p.is_dir() {
                todo.push(p);
            } else if p.extension().is_some_and(|x| x == ext) {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// Everybody with the same file, the first having made the room.
pub fn people<M: Model>(apps: Vec<M::App>) -> Vec<Person<M>> {
    let mut snap = None;
    apps.into_iter()
        .enumerate()
        .map(|(i, mut app)| {
            let (slot, peer) = (i as u32 + 1, 1000 + i as u64);
            let live = match &snap {
                None => {
                    let (l, s) = Live::<M>::seed(slot, peer, &mut app).expect("the room is made");
                    snap = Some(s);
                    l
                }
                Some(s) => Live::<M>::attach(slot, peer, &mut app, std::slice::from_ref(s)).expect("into the room"),
            };
            Person { app, live, inbox: Vec::new() }
        })
        .collect()
}

/// What is done next is this person's: everybody here is in one program, which in life each has of
/// their own.
pub fn turn<M: Model>(p: &mut Person<M>) {
    M::begin(&p.live.sh, &mut p.app);
}

/// What the app does after each thing the person does.
pub fn frame<M: Model>(p: &mut Person<M>) {
    p.live.local(&mut p.app).expect("written");
}

/// What person `i` did goes to the others' inboxes, their pictures at once.
pub fn say<M: Model>(p: &mut [Person<M>], i: usize) {
    let Person { app, live, .. } = &mut p[i];
    live.local(app).expect("written");
    let up = live.model.uploads();
    if let Some(u) = live.outgoing() {
        for (j, o) in p.iter_mut().enumerate() {
            if j != i {
                o.inbox.push(u.clone());
            }
        }
    }
    for (h, b) in up {
        for (j, o) in p.iter_mut().enumerate() {
            if j != i {
                o.live.model.blob(&o.live.sh, &h, b.to_vec(), &mut o.app);
            }
        }
    }
}

/// Person `i` takes the first `n` of what came.
pub fn hear<M: Model>(p: &mut Person<M>, n: usize) {
    let n = n.min(p.inbox.len());
    let u: Vec<Vec<u8>> = p.inbox.drain(..n).collect();
    if !u.is_empty() {
        p.live.hear(&mut p.app, u.iter().map(Vec::as_slice), false).expect("taken in");
    }
}

pub fn settle<M: Model>(p: &mut [Person<M>]) {
    for i in 0..p.len() {
        say(p, i);
    }
    for x in p.iter_mut() {
        hear(x, usize::MAX);
    }
}

/// What somebody who comes in now gets, into `app` (with the first file open): the room as it is
/// for this person.
pub fn afresh<M: Model>(p: &Person<M>, mut app: M::App) -> M::App {
    let s = p.live.sh.snapshot().expect("a snapshot");
    let mut l = Live::<M>::attach(p.live.sh.slot, 77_000 + p.live.sh.slot as u64, &mut app, &[s]).expect("into the room");
    for h in l.model.wanted() {
        if let Some(b) = p.live.model.bytes(&h) {
            l.model.blob(&l.sh, &h, b.to_vec(), &mut app);
        }
    }
    app
}

/// Where two JSON documents first differ.
pub fn differ(a: &Value, b: &Value, at: &str) -> Option<String> {
    let short = |v: &Value| v.to_string().chars().take(300).collect::<String>();
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for k in x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))) {
                match (x.get(k), y.get(k)) {
                    (Some(p), Some(q)) => {
                        if let Some(d) = differ(p, q, &format!("{at}/{k}")) {
                            return Some(d);
                        }
                    }
                    (p, q) => return Some(format!("{at}/{k}: {} | {}", p.map_or("-".into(), short), q.map_or("-".into(), short))),
                }
            }
            None
        }
        (Value::Array(x), Value::Array(y)) => {
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                if let Some(d) = differ(p, q, &format!("{at}/{i}")) {
                    return Some(d);
                }
            }
            (x.len() != y.len()).then(|| format!("{at}: {} things | {} things; {} | {}", x.len(), y.len(), x.get(y.len()).map_or("-".into(), short), y.get(x.len()).map_or("-".into(), short)))
        }
        _ => (a != b).then(|| format!("{at}: {} | {}", short(a), short(b))),
    }
}

/// Parameters for a command from its description (`{"size": number, "value"?: "left|right"}`): a
/// value of each kind it names. What it can't read it leaves out.
pub fn params(desc: &str, r: &mut Rng, special: &mut dyn FnMut(&mut Rng, &str, &str) -> Option<Value>) -> Value {
    let mut out = Map::new();
    let Some(from) = desc.find('{') else { return Value::Object(out) };
    let body = desc[from + 1..].split(" → ").next().unwrap_or("");
    // the parts at the top level
    let (mut depth, mut quote, mut start) = (0i32, false, 0);
    let mut parts = Vec::new();
    for (i, c) in body.char_indices() {
        match c {
            '"' => quote = !quote,
            '{' | '[' | '(' if !quote => depth += 1,
            '}' if !quote && depth == 0 => {
                parts.push(&body[start..i]);
                start = body.len();
                break;
            }
            '}' | ']' | ')' if !quote => depth -= 1,
            ',' if !quote && depth == 0 => {
                parts.push(&body[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < body.len() {
        parts.push(&body[start..]);
    }
    for p in parts {
        // "key"?: kind, or without the quotes
        let p = p.trim();
        let (key, rest) = match p.strip_prefix('"') {
            Some(p) => match p.split_once('"') {
                Some(x) => x,
                None => continue,
            },
            None => p.split_at(p.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(p.len())),
        };
        let rest = rest.trim_start();
        if key.is_empty() {
            continue;
        }
        let optional = rest.starts_with('?');
        let kind = rest.trim_start_matches('?').trim_start_matches(':').trim();
        if optional && r.n(3) == 0 {
            continue;
        }
        if let Some(v) = special(r, key, kind).or_else(|| value(kind, r)) {
            out.insert(key.into(), v);
        }
    }
    Value::Object(out)
}

fn value(kind: &str, r: &mut Rng) -> Option<Value> {
    let kind = kind.split('(').next().unwrap_or("").trim();
    if kind.contains('"') {
        // "a|b|c" or "a" | "b" | null
        let words: Vec<&str> = kind.split(['"', '|']).map(str::trim).filter(|w| !w.is_empty() && !w.contains(' ') && *w != "null" && *w != "…").collect();
        let words: Vec<&str> = words.into_iter().filter(|w| !matches!(*w, "string" | "bool" | "number" | ",")).collect();
        if words.is_empty() {
            return None;
        }
        let w = *r.pick(&words);
        return Some(if w.contains("RRGGBB") { json!(["FF0000", "00B050", "1F4E79"][r.n(3)]) } else { json!(w) });
    }
    let first = kind.split([' ', '|', ',', ';']).next().unwrap_or("");
    // left|right|top without the quotes
    let words: Vec<&str> = kind.split([' ', '{', '[', ';', ',']).next().unwrap_or("").split('|').map(str::trim).filter(|w| w.starts_with(|c: char| c.is_ascii_alphabetic()) && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')).collect();
    let known = ["bool", "boolean", "true", "false", "string", "text", "number", "pt", "points", "percent", "int", "integer", "px", "index", "n", "count", "float", "degrees", "lines", "rows", "cols", "ms", "name", "id", "path", "null"];
    if words.len() > 1 && !known.contains(&first) {
        let words: Vec<&str> = words.into_iter().filter(|w| !known.contains(w)).collect();
        return (!words.is_empty()).then(|| json!(*r.pick(&words)));
    }
    Some(match first {
        "bool" | "boolean" => json!(r.n(2) == 0),
        "true" | "false" => json!(first == "true"),
        "string" | "text" => json!(["Zdeněk", "a", "Two words", "x¹😀", "1"][r.n(5)]),
        "number" | "pt" | "points" | "percent" | "int" | "integer" | "px" | "index" | "n" | "count" | "float" | "degrees" | "lines" | "rows" | "cols" => json!([1, 2, 3, 12, 40][r.n(5)]),
        _ => match first.split_once("..").or_else(|| first.split_once('-').or_else(|| first.split_once('–'))) {
            Some((a, b)) => {
                let (a, b): (i64, i64) = (a.trim().parse().ok()?, b.trim_matches('.').trim().parse().ok()?);
                json!(a + r.n((b - a + 1).clamp(1, 1000) as usize) as i64)
            }
            None => json!(first.parse::<f64>().ok()?),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_description_makes_parameters() {
        let mut r = Rng::new(3);
        let v = params(r#"{"size": number, "value": "left|right", "on"?: bool, "level": 0-8, "color": "RRGGBB" | "auto", "at": Pos}"#, &mut r, &mut |_, _, _| None);
        assert!(v["size"].is_number() && ["left", "right"].contains(&v["value"].as_str().unwrap()), "{v}");
        assert!(v["level"].as_i64().unwrap() <= 8 && v["color"].is_string() && v.get("at").is_none(), "{v}");
        assert_eq!(params("no parameters", &mut r, &mut |_, _, _| None), json!({}));
    }
}

/// Written to `$BLANK` when that is set (craft.sh's tests: `out/blank`, kept in `office/blank/`).
pub fn blank(name: &str, bytes: &[u8]) {
    if let Some(d) = std::env::var_os("BLANK") {
        std::fs::write(std::path::Path::new(&d).join(name), bytes).unwrap();
    }
}
