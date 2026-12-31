//! A presentation read from a file again has other ids: slides, layouts and media are numbered as
//! they are read. What is the same in an earlier version of it gets the ids it has there.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use deckcraft_engine::model::text::TextBody;
use deckcraft_engine::model::{band_id, renamed, Master, Presentation, Shape, ShapeKind, Slide};
use osada_sync::node::pair_by;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;

type Ids = HashMap<u32, u32>;
/// Ids by the name of their type (`SlideId`, …).
type Map = HashMap<&'static str, Ids>;

/// What is new gets an id from the band no member of a room has, in a room one of the person's own
/// (two people can bring something new each at once).
const NEW: u32 = 1 << 20;
fn new_id(taken: &mut u32) -> u32 {
    band_id().unwrap_or_else(|| {
        *taken += 1;
        *taken
    })
}

fn apply<T: Serialize + DeserializeOwned>(v: &T, map: &Map) -> Option<T> {
    let map = map.clone();
    serde_json::from_value(renamed(v, Box::new(move |t, id| map.get(t).and_then(|m| m.get(&id)).copied().unwrap_or(id))).ok()?).ok()
}
/// With no ids in it.
fn bare<T: Serialize>(v: &T) -> Value {
    renamed(v, Box::new(|_, _| 0)).unwrap_or_default()
}

fn flat<'a>(v: &'a [Shape], out: &mut Vec<&'a Shape>) {
    for s in v {
        out.push(s);
        flat(s.children(), out);
    }
}
/// A shape without what is in it.
fn single(s: &Shape) -> Value {
    match &s.kind {
        ShapeKind::Group { child, .. } => bare(&Shape { kind: ShapeKind::Group { children: Vec::new(), child: *child }, ..s.clone() }),
        _ => bare(s),
    }
}

fn shapes(was: &[Shape], now: &[Shape], taken: &mut u32) -> Ids {
    let (mut a, mut b) = (Vec::new(), Vec::new());
    flat(was, &mut a);
    flat(now, &mut b);
    let (av, bv): (Vec<Value>, Vec<Value>) = (a.iter().map(|s| single(s)).collect(), b.iter().map(|s| single(s)).collect());
    let mut from: Vec<Option<usize>> = vec![None; b.len()];
    let mut free: HashSet<usize> = (0..a.len()).collect();
    let kind = |s: &Shape| std::mem::discriminant(&s.kind);
    // the very same; then of one name and kind, by the id the file has kept or the nearest place
    let same = |i: usize, j: usize| av[i] == bv[j];
    let like = |i: usize, j: usize| a[i].name == b[j].name && kind(a[i]) == kind(b[j]);
    // (one without a name gets one when it is written) of one id and kind; without a name, of one kind
    let id = |i: usize, j: usize| a[i].id == b[j].id && kind(a[i]) == kind(b[j]);
    let unnamed = |i: usize, j: usize| (a[i].name.is_empty() || b[j].name.is_empty()) && kind(a[i]) == kind(b[j]);
    for (n, fits) in [&same as &dyn Fn(usize, usize) -> bool, &like, &id, &unnamed].into_iter().enumerate() {
        for j in 0..b.len() {
            if from[j].is_some() {
                continue;
            }
            let best = free.iter().copied().filter(|&i| fits(i, j)).min_by_key(|&i| (a[i].id != b[j].id, i.abs_diff(j), n));
            if let Some(i) = best {
                free.remove(&i);
                from[j] = Some(i);
            }
        }
    }
    b.iter()
        .zip(from)
        .map(|(s, f)| {
            (s.id.0, f.map_or_else(|| new_id(taken), |i| a[i].id.0))
        })
        .collect()
}

fn words(s: &Slide) -> HashSet<String> {
    let mut v = Vec::new();
    flat(&s.shapes, &mut v);
    let mut out = HashSet::new();
    let mut of = |t: &TextBody| t.paragraphs.iter().for_each(|p| out.extend(p.text().split_whitespace().map(str::to_string)));
    for s in v {
        s.text.iter().for_each(&mut of);
        if let ShapeKind::Table(t) = &s.kind {
            t.rows.iter().flat_map(|r| &r.cells).for_each(|c| of(&c.text));
        }
    }
    of(&s.notes);
    out
}
fn ids_of(s: &Slide) -> HashSet<u32> {
    let mut v = Vec::new();
    flat(&s.shapes, &mut v);
    v.iter().map(|s| s.id.0).collect()
}

/// `now` with the ids of `was`.
pub fn align(was: &Presentation, now: &Presentation) -> Option<Presentation> {
    let mut taken = NEW;
    let mut see = |n: u32| {
        if n >> 20 == NEW >> 20 {
            taken = taken.max(n);
        }
    };
    was.slides.iter().for_each(|s| see(s.id.0));
    was.media.iter().for_each(|m| see(m.id.0));
    for m in &was.masters {
        see(m.id.0);
        m.layouts.iter().for_each(|l| see(l.id.0));
    }
    let mut max = |v: &[Shape]| {
        let mut f = Vec::new();
        flat(v, &mut f);
        f.iter().for_each(|s| see(s.id.0));
    };
    was.slides.iter().for_each(|s| max(&s.shapes));
    was.masters.iter().for_each(|m| { max(&m.shapes); m.layouts.iter().for_each(|l| max(&l.shapes)); });
    let mut map = Map::new();
    // media by what they are
    let ids = map.entry("MediaId").or_default();
    let mut free: Vec<_> = was.media.iter().collect();
    for m in &now.media {
        let i = free.iter().position(|o| o.data == m.data && o.link == m.link && o.content_type == m.content_type);
        ids.insert(m.id.0, match i {
            Some(i) => free.remove(i).id.0,
            None => new_id(&mut taken)
        });
    }
    let media = map.clone();
    // the ids of media are as good as their bytes from here on
    let plain = |s: &Slide| -> Value { apply(s, &media).map(|s| bare(&s)).unwrap_or_default() };
    // masters and layouts by name and place
    let name = |m: &Master| (m.name.clone(), m.theme.name.clone());
    let from = pair_by(was.masters.len(), now.masters.len(), |a, b| name(&was.masters[a]) == name(&now.masters[b]), |_, _| true);
    let mut old_masters: HashMap<u32, &Arc<Master>> = HashMap::new();
    for (m, f) in now.masters.iter().zip(&from) {
        let o = f.map(|i| &was.masters[i]);
        let id = o.map_or_else(|| new_id(&mut taken), |o| o.id.0);
        map.entry("MasterId").or_default().insert(m.id.0, id);
        o.map(|o| old_masters.insert(m.id.0, o));
        let none = Vec::new();
        let ol = o.map_or(&none, |o| &o.layouts);
        let from = pair_by(ol.len(), m.layouts.len(), |a, b| ol[a].name == m.layouts[b].name && ol[a].kind == m.layouts[b].kind, |_, _| false);
        for (l, f) in m.layouts.iter().zip(from) {
            let id = f.map_or_else(|| new_id(&mut taken), |i| ol[i].id.0);
            map.entry("LayoutId").or_default().insert(l.id.0, id);
        }
    }
    for (o, n) in [(&was.notes_master, &now.notes_master), (&was.handout_master, &now.handout_master)] {
        if let (Some(o), Some(n)) = (o, n) {
            map.entry("MasterId").or_default().insert(n.id.0, o.id.0);
        }
    }
    // slides: the same, or by their words
    let (a, b): (Vec<Value>, Vec<Value>) = (was.slides.iter().map(|s| plain(s)).collect(), now.slides.iter().map(|s| plain(s)).collect());
    let mut from = pair_by(was.slides.len(), now.slides.len(), |i, j| a[i] == b[j], |_, _| false);
    // the others by how much is the same: their words, their shapes' ids (which a file keeps),
    // whatever place they have now
    let mut free: Vec<usize> = (0..a.len()).filter(|i| !from.contains(&Some(*i))).collect();
    let of = |s: &Slide| (words(s), ids_of(s));
    let olds: Vec<_> = free.iter().map(|&i| (i, of(&was.slides[i]))).collect();
    let mut like = Vec::new();
    for (j, _) in from.iter().enumerate().filter(|x| x.1.is_none()) {
        let (w, h) = of(&now.slides[j]);
        let part = |x: usize, a: usize, b: usize| if a.max(b) == 0 { 0.0 } else { x as f64 / a.max(b) as f64 };
        for (i, (ow, oh)) in &olds {
            let mut n = 3.0 * part(ow.intersection(&w).count(), ow.len(), w.len()) + part(oh.intersection(&h).count(), oh.len(), h.len());
            if a[*i] == b[j] {
                n += 4.0;
            }
            if n > 0.4 || (n > 0.0 || oh.is_empty() && h.is_empty()) && a.len() == b.len() && *i == j {
                like.push((n - 0.001 * i.abs_diff(j).min(100) as f64, *i, j));
            }
        }
    }
    like.sort_by(|a, b| b.0.total_cmp(&a.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    for (_, i, j) in like {
        if from[j].is_none() && free.contains(&i) {
            free.retain(|x| *x != i);
            from[j] = Some(i);
        }
    }
    for (s, f) in now.slides.iter().zip(&from) {
        let id = f.map_or_else(|| new_id(&mut taken), |i| was.slides[i].id.0);
        map.entry("SlideId").or_default().insert(s.id.0, id);
    }
    // each with its shapes' ids
    let mut out = now.clone();
    let mut with = |o: &[Shape], n: &[Shape]| {
        let mut m = map.clone();
        m.insert("ShapeId", shapes(o, n, &mut taken));
        m
    };
    for (s, f) in out.slides.iter_mut().zip(&from) {
        let m = with(f.map_or(&[], |i| &was.slides[i].shapes), &s.shapes);
        *s = Arc::new(apply(&**s, &m)?);
    }
    for m in &mut out.masters {
        let o = old_masters.get(&m.id.0);
        let ls = m.layouts.iter().map(|l| {
            let id = map.get("LayoutId").and_then(|x| x.get(&l.id.0));
            let ol = o.and_then(|o| o.layouts.iter().find(|x| Some(&x.id.0) == id));
            apply(l, &with(ol.map_or(&[], |l| &l.shapes), &l.shapes))
        });
        let layouts = ls.collect::<Option<Vec<_>>>()?;
        let x = with(o.map_or(&[], |o| &o.shapes), &m.shapes);
        *m = Arc::new(Master { layouts, ..apply(&Master { layouts: Vec::new(), ..(**m).clone() }, &x)? });
    }
    for (o, n) in [(&was.notes_master, &mut out.notes_master), (&was.handout_master, &mut out.handout_master)] {
        if let Some(n) = n {
            let x = with(o.as_ref().map_or(&[], |o| &o.shapes), &n.shapes);
            *n = Arc::new(apply(&**n, &x)?);
        }
    }
    let (slides, masters, media) = (std::mem::take(&mut out.slides), std::mem::take(&mut out.masters), std::mem::take(&mut out.media));
    let (nm, hm) = (out.notes_master.take(), out.handout_master.take());
    let mut out = apply(&out, &map)?;
    out.media = media
        .into_iter()
        .map(|mut m| {
            m.id.0 = map["MediaId"].get(&m.id.0).copied().unwrap_or(m.id.0);
            // the very bytes, so they are known for the same
            if let Some(o) = was.media.iter().find(|o| o.id == m.id && o.data == m.data) {
                m.data = o.data.clone();
            }
            m
        })
        .collect();
    (out.slides, out.masters, out.notes_master, out.handout_master) = (slides, masters, nm, hm);
    // what is the same is the very same
    for s in &mut out.slides {
        if let Some(o) = was.slides.iter().find(|o| o.id == s.id && *o == s) {
            *s = o.clone();
        }
    }
    Some(out)
}
