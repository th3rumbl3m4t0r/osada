//! A story as one text: its characters, each with attributes. A paragraph's end is a character of
//! its own (`PARA`) that carries the paragraph's properties, so splitting and joining paragraphs is
//! putting in and taking out a character: two people's changes around it merge. An object in the
//! text (a picture, a field, a table) is a character too, with what it is in an attribute.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use loro::{cursor::PosType, ExpandType, LoroDoc, LoroResult, LoroText, StyleConfig, StyleConfigMap, TextDelta};
use serde_json::Value;

use crate::value::{from_loro, to_loro};

/// The end of a paragraph (a code point that is no character, so no text has it).
pub const PARA: char = '\u{FDD0}';
/// A table (its attribute `t` says which), between two paragraphs.
pub const TABLE: char = '\u{FDD1}';
/// Something in the text that is no character: its attribute `o` says what.
pub const OBJ: char = '\u{FFFC}';

/// The attribute that says what an object is: two with different ones are different objects.
fn identity(c: char) -> Option<&'static str> {
    match c {
        OBJ => Some("o"),
        TABLE => Some("t"),
        _ => None,
    }
}

/// A character of a document's text that isn't one of the above by accident.
pub fn plain(c: char) -> char {
    if matches!(c, PARA | TABLE) {
        '\u{FFFD}'
    } else {
        c
    }
}

pub type Attrs = Arc<BTreeMap<String, Value>>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rich {
    pub spans: Vec<(String, Attrs)>,
}

impl Rich {
    pub fn push(&mut self, s: &str, a: &Attrs) {
        if s.is_empty() {
            return;
        }
        match self.spans.last_mut() {
            Some((t, b)) if Arc::ptr_eq(b, a) || b == a => t.push_str(s),
            _ => self.spans.push((s.to_string(), a.clone())),
        }
    }
    pub fn text(&self) -> String {
        self.spans.iter().map(|s| s.0.as_str()).collect()
    }
    /// Its length in characters (Loro's positions).
    pub fn len(&self) -> usize {
        self.spans.iter().map(|s| s.0.chars().count()).sum()
    }
    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }
    fn flat(&self) -> Vec<(char, &Attrs)> {
        self.spans.iter().flat_map(|(s, a)| s.chars().map(move |c| (c, a))).collect()
    }
    fn from_delta(d: Vec<TextDelta>) -> Rich {
        let mut r = Rich::default();
        for x in d {
            if let TextDelta::Insert { insert, attributes } = x {
                let a: BTreeMap<String, Value> = attributes.iter().flatten().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.to_string(), from_loro(v))).collect();
                r.push(&insert, &Arc::new(a));
            }
        }
        r
    }
}

/// How attributes grow with what is typed at their end: a character's (`c…`) do, as in any word
/// processor; a paragraph's and an object's (`p…`, `o`, `t`) belong to their one character.
#[derive(Default)]
pub struct Styles {
    known: Mutex<BTreeSet<String>>,
}

impl Styles {
    fn learn<'a>(&self, doc: &LoroDoc, keys: impl Iterator<Item = &'a String>) {
        let mut k = self.known.lock().unwrap_or_else(|e| e.into_inner());
        let n = k.len();
        for x in keys {
            if !k.contains(x) {
                k.insert(x.clone());
            }
        }
        if k.len() != n || n == 0 {
            let mut m = StyleConfigMap::new();
            for x in k.iter() {
                let e = if x.starts_with('c') { ExpandType::After } else { ExpandType::None };
                m.insert(x.as_str().into(), StyleConfig { expand: e });
            }
            doc.config_text_style(m);
        }
    }
}

/// What to do to the old characters to get the new ones.
#[derive(Debug, PartialEq, Clone, Copy)]
enum Step {
    Keep(usize),
    Take(usize),
    Put(usize),
}

fn same(a: &(char, &Attrs), b: &(char, &Attrs)) -> bool {
    a.0 == b.0 && identity(a.0).is_none_or(|k| a.1.get(k) == b.1.get(k))
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '\''
}
/// Between these two characters a word doesn't go on (each of a script without spaces is one).
fn parts(x: char, y: char) -> bool {
    !(word(x) && word(y) && x < '\u{2E80}' && y < '\u{2E80}' || x.is_whitespace() && y.is_whitespace())
}

/// The steps of `a` to `b`: what both begin and end with is kept; the middle by Myers' diff of its
/// words while it is small, as one replacement when it is not. By words, not characters: two
/// people's changes of one text, each made of letters they happen to share, would weave.
fn steps(a: &[(char, &Attrs)], b: &[(char, &Attrs)]) -> Vec<Step> {
    let mut pre = a.iter().zip(b).take_while(|(x, y)| same(x, y)).count();
    let mut suf = a[pre..].iter().rev().zip(b[pre..].iter().rev()).take_while(|(x, y)| same(x, y)).count();
    let mut out = Vec::new();
    if pre + suf == a.len() || pre + suf == b.len() {
        push(&mut out, Step::Keep(pre));
        push(&mut out, Step::Take(a.len() - pre - suf));
        push(&mut out, Step::Put(b.len() - pre - suf));
    } else {
        let whole = |t: &[(char, &Attrs)], i: usize| i == 0 || i >= t.len() || parts(t[i - 1].0, t[i].0);
        while pre > 0 && !(whole(a, pre) && whole(b, pre)) {
            pre -= 1;
        }
        while suf > 0 && !(whole(a, a.len() - suf) && whole(b, b.len() - suf)) {
            suf -= 1;
        }
        push(&mut out, Step::Keep(pre));
        middle(&a[pre..a.len() - suf], &b[pre..b.len() - suf], &mut out);
    }
    push(&mut out, Step::Keep(suf));
    settle(a, b, out)
}

/// How good a place between two characters is for a change to begin or end at.
fn seam(x: Option<char>, y: Option<char>) -> u8 {
    match (x, y) {
        (None | Some(PARA | TABLE), _) => 4,
        (_, None | Some(TABLE)) => 3,
        (Some(x), Some(y)) if x.is_whitespace() && !y.is_whitespace() => 3,
        (Some(x), Some(y)) if word(x) && word(y) => 0,
        _ => 1,
    }
}

/// Where the same characters stand on both sides of a change it could as well be a few places to
/// the left or right ("one two" to "one ten two": `ten `, or `en t` after the t). What somebody
/// else puts in there at the same time stands well only next to whole words.
fn settle(a: &[(char, &Attrs)], b: &[(char, &Attrs)], steps: Vec<Step>) -> Vec<Step> {
    let mut v = steps;
    let (mut ia, mut ib) = (0, 0);
    for i in 0..v.len() {
        let (text, s, n) = match v[i] {
            Step::Keep(n) => {
                ia += n;
                ib += n;
                continue;
            }
            Step::Take(n) => (a, ia, n),
            Step::Put(n) => (b, ib, n),
        };
        let keep = |s: Option<&Step>| match s {
            Some(Step::Keep(n)) => *n,
            _ => 0,
        };
        let (left, right) = (i.checked_sub(1).map_or(0, |j| keep(v.get(j))), keep(v.get(i + 1)));
        let like = |x: usize, y: usize| same(&text[x], &text[y]) && (Arc::ptr_eq(text[x].1, text[y].1) || text[x].1 == text[y].1);
        let l = (1..=left.min(200)).take_while(|k| like(s - k, s + n - k)).count();
        let r = (1..=right.min(200)).take_while(|k| like(s + k - 1, s + n + k - 1)).count();
        let at = |s: usize| {
            let c = |i: usize| text.get(i).map(|c| c.0);
            seam(s.checked_sub(1).and_then(c), c(s)) + seam(c(s + n - 1), c(s + n))
        };
        let mut best = (at(s), s);
        for t in (s - l..s).rev().chain(s + 1..=s + r) {
            if at(t) > best.0 {
                best = (at(t), t);
            }
        }
        let t = best.1;
        if t != s {
            if i == 0 {
                // (nothing was kept before it)
                v.insert(0, Step::Keep(0));
                return settle_at(v, 1, t as isize - s as isize, a, b);
            }
            return settle_at(v, i, t as isize - s as isize, a, b);
        }
        match v[i] {
            Step::Take(n) => ia += n,
            Step::Put(n) => ib += n,
            Step::Keep(_) => {}
        }
    }
    v.retain(|s| !matches!(s, Step::Keep(0) | Step::Take(0) | Step::Put(0)));
    v
}

fn settle_at(mut v: Vec<Step>, i: usize, by: isize, a: &[(char, &Attrs)], b: &[(char, &Attrs)]) -> Vec<Step> {
    if let Step::Keep(n) = &mut v[i - 1] {
        *n = n.saturating_add_signed(by);
    }
    match v.get_mut(i + 1) {
        Some(Step::Keep(n)) => *n = n.saturating_add_signed(-by),
        _ => v.insert(i + 1, Step::Keep(-by as usize)),
    }
    // the ones before stand well already, this one now too: at most once for each
    settle(a, b, v)
}

fn push(v: &mut Vec<Step>, s: Step) {
    let (Step::Keep(n) | Step::Take(n) | Step::Put(n)) = s;
    if n == 0 {
        return;
    }
    match (v.last_mut(), s) {
        (Some(Step::Keep(m)), Step::Keep(n)) | (Some(Step::Take(m)), Step::Take(n)) | (Some(Step::Put(m)), Step::Put(n)) => *m += n,
        _ => v.push(s),
    }
}

/// More words changed than this are one replacement.
const FAR: usize = 600;

fn middle(a: &[(char, &Attrs)], b: &[(char, &Attrs)], out: &mut Vec<Step>) {
    let words = |t: &[(char, &Attrs)]| {
        let mut v = vec![0];
        v.extend((1..t.len()).filter(|&i| parts(t[i - 1].0, t[i].0)));
        v.push(t.len());
        v
    };
    let (wa, wb) = (words(a), words(b));
    let like = |x: usize, y: usize| {
        let (p, q) = (&a[wa[x]..wa[x + 1]], &b[wb[y]..wb[y + 1]]);
        p.len() == q.len() && p.iter().zip(q).all(|(p, q)| same(p, q))
    };
    let (n, m) = (wa.len() as isize - 1, wb.len() as isize - 1);
    let max = ((n + m) as usize).min(FAR) as isize;
    let mut v = vec![0isize; (2 * max + 3) as usize];
    let at = |k: isize| (k + max + 1) as usize;
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let mut found = None;
    'far: for d in 0..=max {
        trace.push(v.clone());
        let mut k = -d;
        while k <= d {
            let mut x = if k == -d || (k != d && v[at(k - 1)] < v[at(k + 1)]) { v[at(k + 1)] } else { v[at(k - 1)] + 1 };
            let mut y = x - k;
            while x < n && y < m && like(x as usize, y as usize) {
                x += 1;
                y += 1;
            }
            v[at(k)] = x;
            if x >= n && y >= m {
                found = Some(d);
                break 'far;
            }
            k += 2;
        }
    }
    let Some(d) = found else {
        push(out, Step::Take(a.len()));
        push(out, Step::Put(b.len()));
        return;
    };
    let (mut x, mut y) = (n, m);
    let mut back = Vec::new();
    for d in (0..=d).rev() {
        let v = &trace[d as usize];
        let k = x - y;
        let pk = if k == -d || (k != d && v[at(k - 1)] < v[at(k + 1)]) { k + 1 } else { k - 1 };
        let px = if d == 0 { 0 } else { v[at(pk)] };
        let py = if d == 0 { 0 } else { px - pk };
        while x > px && y > py {
            back.push(Step::Keep(wa[x as usize] - wa[x as usize - 1]));
            x -= 1;
            y -= 1;
        }
        if d > 0 {
            back.push(if x == px { Step::Put(wb[y as usize] - wb[y as usize - 1]) } else { Step::Take(wa[x as usize] - wa[x as usize - 1]) });
        }
        x = px;
        y = py;
    }
    // between two kept ones what goes, then what comes
    let (mut take, mut put) = (0, 0);
    for s in back.into_iter().rev().chain([Step::Keep(0)]) {
        match s {
            Step::Take(n) => take += n,
            Step::Put(n) => put += n,
            Step::Keep(n) => {
                push(out, Step::Take(std::mem::take(&mut take)));
                push(out, Step::Put(std::mem::take(&mut put)));
                push(out, Step::Keep(n));
            }
        }
    }
}

/// Makes the part of `text` at `at` (characters) that reads `old` read `new`: characters put in and
/// taken out, attributes set and unset, nothing else touched. Returns whether anything was.
pub fn sync(doc: &LoroDoc, styles: &Styles, text: &LoroText, at: usize, old: &Rich, new: &Rich) -> LoroResult<bool> {
    if old == new {
        return Ok(false);
    }
    styles.learn(doc, new.spans.iter().chain(&old.spans).flat_map(|s| s.1.keys()));
    let (a, b) = (old.flat(), new.flat());
    let steps = steps(&a, &b);
    // the characters
    let (mut pos, mut ib) = (at, 0);
    let mut put: Vec<(usize, usize)> = Vec::new();
    for s in &steps {
        match *s {
            Step::Keep(n) => {
                pos += n;
                ib += n;
            }
            Step::Take(n) => text.delete(pos, n)?,
            Step::Put(n) => {
                let t: String = b[ib..ib + n].iter().map(|c| c.0).collect();
                text.insert(pos, &t)?;
                put.push((pos, n));
                pos += n;
                ib += n;
            }
        }
    }
    // the attributes: as they are now (what was put in may have taken its neighbour's) against as
    // they shall be
    let mut now: Vec<Attrs> = Vec::with_capacity(b.len());
    let mut ia = 0;
    let mut put = put.into_iter();
    for s in &steps {
        match *s {
            Step::Keep(n) => {
                now.extend(a[ia..ia + n].iter().map(|c| c.1.clone()));
                ia += n;
            }
            Step::Take(n) => ia += n,
            Step::Put(_) => {
                let (p, n) = put.next().unwrap_or_default();
                let got = Rich::from_delta(text.slice_delta(p, p + n, PosType::Unicode)?);
                now.extend(got.flat().into_iter().map(|c| c.1.clone()));
            }
        }
    }
    let mut open: BTreeMap<String, (usize, Option<Value>)> = BTreeMap::new();
    let mut marks: Vec<(usize, usize, String, Option<Value>)> = Vec::new();
    let mut last: Option<(&Attrs, &Attrs)> = None;
    let mut want: BTreeMap<String, Option<Value>> = BTreeMap::new();
    let empty: Attrs = Attrs::default();
    for i in 0..=b.len() {
        let (n, w) = if i < b.len() { (now.get(i).unwrap_or(&empty), b[i].1) } else { (&empty, &empty) };
        if i < b.len() && last.is_some_and(|(x, y)| Arc::ptr_eq(x, n) && Arc::ptr_eq(y, w)) {
            continue;
        }
        want.clear();
        if i < b.len() && !Arc::ptr_eq(n, w) {
            for (k, v) in w.iter() {
                if n.get(k) != Some(v) {
                    want.insert(k.clone(), Some(v.clone()));
                }
            }
            for k in n.keys() {
                if !w.contains_key(k) {
                    want.insert(k.clone(), None);
                }
            }
        }
        last = (i < b.len()).then_some((n, w));
        let done: Vec<String> = open.iter().filter(|(k, v)| want.get(*k) != Some(&v.1)).map(|(k, _)| k.clone()).collect();
        for k in done {
            if let Some((s, v)) = open.remove(&k) {
                marks.push((s, i, k, v));
            }
        }
        for (k, v) in &want {
            open.entry(k.clone()).or_insert_with(|| (i, v.clone()));
        }
    }
    // (what was put in may have got an attribute nobody has used here yet)
    styles.learn(doc, marks.iter().map(|m| &m.2));
    for (s, e, k, v) in marks {
        match v {
            Some(v) => text.mark(at + s..at + e, &k, to_loro(&v))?,
            None => text.unmark(at + s..at + e, &k)?,
        }
    }
    Ok(true)
}

/// `text` (or its characters `from..to`) as it is.
pub fn read(text: &LoroText, range: Option<(usize, usize)>) -> Rich {
    match range {
        None => Rich::from_delta(text.to_delta()),
        Some((a, b)) => text.slice_delta(a, b.min(text.len_unicode()), PosType::Unicode).map(Rich::from_delta).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_stands_between_words() {
        let a = Attrs::default();
        let f = |s: &str| s.chars().map(|c| if c == '|' { PARA } else { c }).collect::<Vec<_>>();
        let t = |x: &str, y: &str| {
            let (x, y) = (f(x), f(y));
            let (x, y): (Vec<_>, Vec<_>) = (x.iter().map(|c| (*c, &a)).collect(), y.iter().map(|c| (*c, &a)).collect());
            steps(&x, &y)
        };
        use Step::*;
        assert_eq!(t("one two", "one ten two"), vec![Keep(4), Put(4), Keep(3)]);
        assert_eq!(t("one ten two", "one two"), vec![Keep(4), Take(4), Keep(3)]);
        assert_eq!(t("two", "ten two"), vec![Put(4), Keep(3)]);
        assert_eq!(t("ab|", "ab|ab|"), vec![Keep(3), Put(3)]);
        assert_eq!(t("hello", "helllo"), vec![Keep(4), Put(1), Keep(1)]);
        assert_eq!(t("w16w a", "w15w b a"), vec![Take(4), Put(6), Keep(2)]);
        assert_eq!(t("a cat sat", "a dog sat on"), vec![Keep(2), Take(3), Put(3), Keep(4), Put(3)]);
        assert_eq!(t("x|y|", "x|w|y|"), vec![Keep(2), Put(2), Keep(2)]);
    }
}
