//! Random edits by several people, in any order: everyone ends with the same, equal to what their
//! own model says, and nothing typed is lost.
use loro::{ExportMode, LoroDoc, LoroMap};
use osada_sync::node::{read_map, Node, Writer};
use osada_sync::rich::{Attrs, Rich, Styles, OBJ, PARA};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;

type Model = BTreeMap<String, Node>;
type Chars = Vec<(char, Attrs)>;

struct Rng(u64);
impl Rng {
    fn n(&mut self, m: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % m.max(1) as u64) as usize
    }
}
fn attrs(r: &mut Rng, c: char) -> Attrs {
    let mut m = BTreeMap::new();
    if c == PARA {
        if r.n(2) == 0 {
            m.insert("p/align".into(), json!(["left", "right"][r.n(2)]));
        }
    } else if c == OBJ {
        m.insert("o".into(), json!({"pic": r.n(1000), "at": [1, 2.5]}));
    } else {
        for k in ["c/b", "c/i", "c/size"] {
            if r.n(3) == 0 {
                m.insert(k.into(), if k == "c/size" { json!(r.n(3) as f64 + 0.5) } else { json!(true) });
            }
        }
    }
    Arc::new(m)
}
fn chars(t: &Rich) -> Chars {
    t.spans.iter().flat_map(|(s, a)| s.chars().map(|c| (c, a.clone())).collect::<Vec<_>>()).collect()
}
fn rich(v: &[(char, Attrs)]) -> Rich {
    let mut r = Rich::default();
    for (c, a) in v {
        r.push(&c.to_string(), a);
    }
    r
}
fn typed(r: &mut Rng) -> String {
    let n = 1 + r.n(5);
    (0..n).map(|_| ['a', 'b', 'ř', '😀', ' ', PARA, OBJ, 'c'][r.n(8)]).collect()
}
fn edit(r: &mut Rng, m: &mut Model) {
    let Some(Node::Text(t)) = m.get_mut("body") else { panic!() };
    let mut v = chars(t);
    match r.n(6) {
        0..=2 => {
            let at = r.n(v.len() + 1);
            for (i, c) in typed(r).chars().enumerate() {
                let a = attrs(r, c);
                v.insert(at + i, (c, a));
            }
        }
        3 if !v.is_empty() => {
            let at = r.n(v.len());
            let n = r.n(6).min(v.len() - at);
            v.drain(at..at + n);
        }
        4 if !v.is_empty() => {
            let at = r.n(v.len());
            let e = (at + r.n(9)).min(v.len());
            for x in &mut v[at..e] {
                if x.0 != PARA && x.0 != OBJ {
                    let mut m = (*x.1).clone();
                    if m.remove("c/b").is_none() {
                        m.insert("c/b".into(), json!(true));
                    }
                    x.1 = Arc::new(m);
                }
            }
        }
        _ => {}
    }
    *t = rich(&v);
    let Some(Node::List(l)) = m.get_mut("items") else { panic!() };
    match r.n(5) {
        0 => {
            let id = r.n(1 << 40);
            l.insert(r.n(l.len() + 1), Node::Map([("id".into(), Node::Val(json!(id))), ("x".into(), Node::Val(json!(r.n(9))))].into()));
        }
        1 if !l.is_empty() => {
            l.remove(r.n(l.len()));
        }
        2 if l.len() > 1 => {
            let x = l.remove(r.n(l.len()));
            l.insert(r.n(l.len() + 1), x);
        }
        3 if !l.is_empty() => {
            let i = r.n(l.len());
            if let Node::Map(m) = &mut l[i] {
                m.insert("x".into(), Node::Val(json!({"v": r.n(99)})));
                m.insert("sub".into(), Node::List(vec![Node::Val(json!(r.n(5)))]));
            }
        }
        _ => {
            m.insert(format!("k{}", r.n(4)), Node::Val(json!(r.n(100) as f64 / 7.0)));
        }
    }
}
struct Peer {
    doc: LoroDoc,
    st: Styles,
    m: Model,
    sent: loro::VersionVector,
}
impl Peer {
    fn root(&self) -> LoroMap {
        self.doc.get_map("m")
    }
    fn local(&mut self, new: Model) {
        Writer { doc: &self.doc, styles: &self.st }.sync_map(&self.root(), &self.m, &new).unwrap();
        self.doc.commit();
        self.m = new;
        assert_eq!(read_map(&self.root()), self.m, "what Loro has is not what the model is");
    }
    fn out(&mut self) -> Vec<u8> {
        let u = self.doc.export(ExportMode::updates(&self.sent)).unwrap();
        self.sent = self.doc.oplog_vv();
        u
    }
}

#[test]
fn everyone_ends_with_the_same() {
    for seed in 1..160u64 {
        let mut r = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1);
        let m: Model = [("body".into(), Node::Text(Rich::default())), ("items".into(), Node::List(vec![]))].into();
        let first = LoroDoc::new();
        Writer { doc: &first, styles: &Styles::default() }.fill_map(&first.get_map("m"), &m).unwrap();
        first.commit();
        let snap = first.export(ExportMode::Snapshot).unwrap();
        let mut p: Vec<Peer> = (0..3)
            .map(|i| {
                let doc = LoroDoc::new();
                doc.set_peer_id(100 + i).unwrap();
                doc.import(&snap).unwrap();
                let sent = doc.oplog_vv();
                Peer { doc, st: Styles::default(), m: m.clone(), sent }
            })
            .collect();
        let mut wire: Vec<Vec<Vec<u8>>> = vec![vec![]; 3];
        for _ in 0..60 {
            let i = r.n(3);
            if r.n(3) > 0 {
                let mut n = p[i].m.clone();
                edit(&mut r, &mut n);
                p[i].local(n);
                let u = p[i].out();
                for (j, w) in wire.iter_mut().enumerate() {
                    if j != i {
                        w.push(u.clone());
                    }
                }
            } else if !wire[i].is_empty() {
                // in any order, some twice
                let k = r.n(wire[i].len());
                let u = if r.n(5) == 0 { wire[i][k].clone() } else { wire[i].remove(k) };
                p[i].doc.import(&u).unwrap();
                p[i].sent = p[i].doc.oplog_vv();
                p[i].m = read_map(&p[i].root());
            }
        }
        for i in 0..3 {
            for u in wire[i].drain(..) {
                p[i].doc.import(&u).unwrap();
            }
            p[i].m = read_map(&p[i].root());
        }
        assert_eq!(p[0].m, p[1].m, "seed {seed}");
        assert_eq!(p[1].m, p[2].m, "seed {seed}");
    }
}

fn body(s: &[(&str, &Attrs)]) -> Model {
    let mut r = Rich::default();
    for (t, a) in s {
        r.push(&t.replace('¶', &PARA.to_string()), a);
    }
    BTreeMap::from([("body".to_string(), Node::Text(r))])
}

#[test]
fn a_split_and_a_bold_meet() {
    let none = Attrs::default();
    let bold: Attrs = Arc::new([("c/b".to_string(), json!(true))].into());
    let start = body(&[("one big word¶", &none)]);
    let d = LoroDoc::new();
    Writer { doc: &d, styles: &Styles::default() }.fill_map(&d.get_map("m"), &start).unwrap();
    d.commit();
    let snap = d.export(ExportMode::Snapshot).unwrap();
    let go = |peer: u64, to: &Model| {
        let doc = LoroDoc::new();
        doc.set_peer_id(peer).unwrap();
        doc.import(&snap).unwrap();
        Writer { doc: &doc, styles: &Styles::default() }.sync_map(&doc.get_map("m"), &start, to).unwrap();
        doc.commit();
        doc
    };
    // one makes "big" bold; the other types before it and splits the paragraph (not right at the
    // bold's edge: there Loro may take what is typed at the same moment into the bold)
    let a = go(1, &body(&[("one ", &none), ("big", &bold), (" word¶", &none)]));
    let b = go(2, &body(&[("one¶ and more big word¶", &none)]));
    a.import(&b.export(ExportMode::all_updates()).unwrap()).unwrap();
    b.import(&a.export(ExportMode::all_updates()).unwrap()).unwrap();
    let want = body(&[("one¶ and more ", &none), ("big", &bold), (" word¶", &none)]);
    assert_eq!(read_map(&a.get_map("m")), want);
    assert_eq!(read_map(&b.get_map("m")), want);
}

#[test]
fn nothing_typed_in_one_paragraph_is_lost() {
    let none = Attrs::default();
    let docs: Vec<LoroDoc> = (0..2).map(|_| LoroDoc::new()).collect();
    let st = Styles::default();
    let m = body(&[("¶", &none)]);
    Writer { doc: &docs[0], styles: &st }.fill_map(&docs[0].get_map("m"), &m).unwrap();
    docs[0].commit();
    docs[1].import(&docs[0].export(ExportMode::all_updates()).unwrap()).unwrap();
    let mut ms = [m.clone(), m];
    for n in 0..300 {
        // both type at the same spot at once, then hear each other
        for i in 0..2 {
            let Some(Node::Text(t)) = ms[i].get("body") else { panic!() };
            let mut v = chars(t);
            v.insert(v.len() / 2, (char::from_u32(0x4E00 + n * 2 + i as u32).unwrap(), none.clone()));
            let new = BTreeMap::from([("body".to_string(), Node::Text(rich(&v)))]);
            Writer { doc: &docs[i], styles: &st }.sync_map(&docs[i].get_map("m"), &ms[i], &new).unwrap();
            docs[i].commit();
        }
        let (a, b) = (docs[0].export(ExportMode::all_updates()).unwrap(), docs[1].export(ExportMode::all_updates()).unwrap());
        docs[0].import(&b).unwrap();
        docs[1].import(&a).unwrap();
        for i in 0..2 {
            ms[i] = read_map(&docs[i].get_map("m"));
        }
        assert_eq!(ms[0], ms[1]);
    }
    let Some(Node::Text(t)) = ms[0].get("body") else { panic!() };
    assert_eq!(t.len(), 601);
}
