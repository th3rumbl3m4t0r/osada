//! The rows (or columns) of a sheet by name. A line of the file is named by its place there, one
//! put in since by a name that sorts between its neighbours'. So a cell, a formula's reference or a
//! chart's range means the same lines whatever others put in or took out before them.

use std::fmt;

const DIGITS: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

fn digit(b: u8) -> usize {
    DIGITS.iter().position(|d| *d == b).unwrap_or(0)
}

/// The file's line `n` is (n + 1, ""); (n + 1, x) stands after it, (0, x) before the first.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Line {
    at: u32,
    sub: String,
}

impl Line {
    pub fn file(n: u32) -> Line {
        Line { at: n.saturating_add(1), sub: String::new() }
    }
    /// Its place in the file, when it was there.
    pub fn in_file(&self) -> Option<u32> {
        if self.sub.is_empty() { self.at.checked_sub(1) } else { None }
    }
    pub fn parse(s: &str) -> Option<Line> {
        match s.split_once('~') {
            Some((a, b)) if !b.is_empty() => Some(Line { at: a.parse().ok()?, sub: b.into() }),
            Some(_) => None,
            None => Some(Line::file(s.parse().ok()?)),
        }
    }
}

impl fmt::Display for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.in_file() {
            Some(n) => write!(f, "{n}"),
            None => write!(f, "{}~{}", self.at, self.sub),
        }
    }
}

/// Something between `a` and `b` (none: the end), no beginning of `b`; neither ends in a `0`.
fn between(a: &str, b: Option<&str>) -> String {
    let (mut a, mut b) = (a.as_bytes().iter(), b.map(|b| b.as_bytes().iter()));
    let mut out = String::new();
    loop {
        let x = a.next().map_or(0, |c| digit(*c));
        let y = match &mut b {
            Some(i) => i.next().map_or(0, |c| digit(*c)),
            None => 62,
        };
        if y > x + 1 {
            // at the end there is room to go: what is put in there goes on
            let n = if y == 62 { x + 1 + (61 - x) / 8 } else { (x + y) / 2 };
            out.push(DIGITS[n] as char);
            return out;
        }
        out.push(DIGITS[x] as char);
        if y == x + 1 {
            b = None;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    /// The file's lines from this one on.
    File(u32),
    /// The ones put in, from this one of `ins` on.
    Put(usize),
}

#[derive(Clone, Debug, PartialEq)]
struct Run {
    at: u64,
    len: u64,
    what: What,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Axis {
    /// The file's lines that were taken out: from, to; in order, apart.
    gone: Vec<(u32, u32)>,
    ins: Vec<Line>,
    runs: Vec<Run>,
}

impl Default for Axis {
    fn default() -> Axis {
        Axis::new(Vec::new(), Vec::new())
    }
}

/// What a change of the lines is in the room's map: entries put there and taken out.
#[derive(Default, Debug)]
pub struct Entries {
    pub put: Vec<String>,
    pub out: Vec<String>,
}

const END: u64 = u32::MAX as u64;

impl Axis {
    fn new(mut gone: Vec<(u32, u32)>, mut ins: Vec<Line>) -> Axis {
        gone.sort_unstable();
        let mut g: Vec<(u32, u32)> = Vec::with_capacity(gone.len());
        for (a, b) in gone {
            match g.last_mut() {
                Some(l) if a <= l.1.saturating_add(1) => l.1 = l.1.max(b),
                _ => g.push((a, b)),
            }
        }
        ins.sort_unstable();
        ins.dedup();
        let mut runs: Vec<Run> = Vec::new();
        let (mut i, mut o, mut k) = (0u64, 0u64, 0usize);
        let mut upto = |to: u64, i: &mut u64, runs: &mut Vec<Run>| {
            while o < to {
                while g.get(k).is_some_and(|g| (g.1 as u64) < o) {
                    k += 1;
                }
                let next = g.get(k).copied();
                if let Some((a, b)) = next.filter(|g| g.0 as u64 <= o) {
                    let _ = a;
                    o = b as u64 + 1;
                    continue;
                }
                let end = to.min(next.map_or(u64::MAX, |g| g.0 as u64));
                runs.push(Run { at: *i, len: end - o, what: What::File(o as u32) });
                *i += end - o;
                o = end;
            }
        };
        for (n, l) in ins.iter().enumerate() {
            upto(l.at as u64, &mut i, &mut runs);
            match runs.last_mut() {
                Some(Run { len, what: What::Put(_), .. }) => *len += 1,
                _ => runs.push(Run { at: i, len: 1, what: What::Put(n) }),
            }
            i += 1;
        }
        upto(END, &mut i, &mut runs);
        Axis { gone: g, ins, runs }
    }

    /// From the room's entries (`-a-b.x`: the file's lines a to b are out, `+line`: one put in).
    pub fn read<'a>(entries: impl Iterator<Item = &'a str>) -> Axis {
        let (mut gone, mut ins) = (Vec::new(), Vec::new());
        for e in entries {
            if let Some(l) = e.strip_prefix('+') {
                ins.extend(Line::parse(l).filter(|l| l.in_file().is_none()));
            } else if let Some((a, b)) = e.strip_prefix('-').and_then(|e| e.split('.').next()).and_then(|e| e.split_once('-')) {
                if let (Ok(a), Ok(b)) = (a.parse(), b.parse()) {
                    if a <= b {
                        gone.push((a, b));
                    }
                }
            }
        }
        Axis::new(gone, ins)
    }

    /// As in the file.
    pub fn plain(&self) -> bool {
        self.gone.is_empty() && self.ins.is_empty()
    }

    pub fn line(&self, i: u32) -> Line {
        let i = i as u64;
        let n = self.runs.partition_point(|r| r.at <= i);
        let Some(r) = n.checked_sub(1).and_then(|n| self.runs.get(n)) else { return Line::file(i as u32) };
        match r.what {
            What::File(o) => Line::file(u32::try_from(o as u64 + i - r.at).unwrap_or(u32::MAX - 1)),
            What::Put(k) => self.ins.get(k + (i - r.at) as usize).cloned().unwrap_or_else(|| Line::file(i as u32)),
        }
    }

    /// Where a line is now. Err: it was taken out; the one that came after it is there.
    pub fn index(&self, l: &Line) -> Result<u32, u32> {
        let first = |r: &Run| match r.what {
            What::File(o) => (o as u64 + 1, ""),
            What::Put(k) => (self.ins[k].at as u64, self.ins[k].sub.as_str()),
        };
        let me = (l.at as u64, l.sub.as_str());
        let n = self.runs.partition_point(|r| first(r) <= me);
        let Some(r) = n.checked_sub(1).and_then(|n| self.runs.get(n)) else { return Err(0) };
        let to = |n: u64| (r.at + n) as u32;
        match r.what {
            What::File(o) => {
                let upto = l.at as u64 - o as u64;
                if l.sub.is_empty() && upto <= r.len { Ok(to(upto - 1)) } else { Err(to(upto.min(r.len))) }
            }
            What::Put(k) => match self.ins[k..k + r.len as usize].binary_search(l) {
                Ok(i) => Ok(to(i as u64)),
                Err(i) => Err(to(i as u64)),
            },
        }
    }

    /// The span from `a` to `b` as it is now; none when all of it was taken out.
    pub fn span(&self, a: &Line, b: &Line) -> Option<(u32, u32)> {
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        let lo = self.index(a).unwrap_or_else(|i| i);
        let hi = match self.index(b) {
            Ok(i) => i,
            Err(i) => i.checked_sub(1)?,
        };
        (lo <= hi).then_some((lo, hi))
    }

    /// `n` lines put in before line `i`. `id`: a number nobody else uses.
    pub fn insert(&mut self, i: u32, n: u32, id: &str) -> Entries {
        let before = i.checked_sub(1).map(|i| self.line(i));
        let after = self.line(i);
        let at = before.as_ref().map_or(0, |l| l.at);
        let sub = between(before.as_ref().map_or("", |l| &l.sub), Some(after.sub.as_str()).filter(|_| after.at == at));
        // two numbers of an id never begin alike: each says how long it is
        let id: String = id.split('.').map(|p| format!("{}{p}", DIGITS[p.len().min(61)] as char)).collect();
        let mut width = 1;
        while 62u64.pow(width) < n as u64 {
            width += 1;
        }
        let new: Vec<Line> = (0..n as u64)
            .map(|k| {
                let num: String = (0..width).rev().map(|p| DIGITS[(k / 62u64.pow(p) % 62) as usize] as char).collect();
                Line { at, sub: format!("{sub}{id}{num}V") }
            })
            .collect();
        let put = new.iter().map(|l| format!("+{l}")).collect();
        let mut ins = std::mem::take(&mut self.ins);
        ins.extend(new);
        *self = Axis::new(std::mem::take(&mut self.gone), ins);
        Entries { put, out: Vec::new() }
    }

    /// `n` lines from line `i` on taken out.
    pub fn delete(&mut self, i: u32, n: u32, id: &str) -> Entries {
        let (from, to) = (i as u64, i as u64 + n as u64);
        let mut e = Entries::default();
        let mut gone = std::mem::take(&mut self.gone);
        let mut out = std::collections::HashSet::new();
        for r in &self.runs {
            let (a, b) = (from.max(r.at), to.min(r.at + r.len));
            if a >= b {
                continue;
            }
            match r.what {
                What::File(o) => {
                    let (x, y) = ((o as u64 + a - r.at) as u32, (o as u64 + b - 1 - r.at) as u32);
                    gone.push((x, y));
                    e.put.push(format!("-{x}-{y}.{id}"));
                }
                What::Put(k) => {
                    for j in a - r.at..b - r.at {
                        let j = k + j as usize;
                        e.out.push(format!("+{}", self.ins[j]));
                        out.insert(j);
                    }
                }
            }
        }
        let ins = std::mem::take(&mut self.ins).into_iter().enumerate().filter(|(j, _)| !out.contains(j)).map(|x| x.1).collect();
        *self = Axis::new(gone, ins);
        e
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn n(i: u32) -> Line {
        Line::file(i)
    }

    #[test]
    fn lines_keep_their_names() {
        let mut a = Axis::default();
        assert!(a.plain() && a.line(1_048_575) == n(1_048_575) && a.index(&n(7)) == Ok(7));
        a.insert(3, 2, "1.1");
        assert_eq!((a.line(2), a.line(5)), (n(2), n(3)));
        assert_eq!((a.index(&n(3)), a.index(&a.line(4))), (Ok(5), Ok(4)));
        let put = a.line(4);
        a.delete(1, 3, "1.2");
        // left: 0, the second put in, 3, 4…
        assert_eq!((a.line(1), a.line(2)), (put.clone(), n(3)));
        assert_eq!((a.index(&n(1)), a.index(&n(2)), a.index(&n(3))), (Err(1), Err(1), Ok(2)));
        assert_eq!((a.span(&n(1), &n(3)), a.span(&n(1), &n(2)), a.span(&n(0), &n(2))), (Some((1, 2)), None, Some((0, 0))));
        assert_eq!(Line::parse(&put.to_string()), Some(put));
        let mut b = Axis::default();
        b.insert(0, 1, "1.1");
        assert_eq!((b.line(1), b.index(&n(0))), (n(0), Ok(1)));
        b.insert(0, 1, "1.2");
        assert_eq!(b.index(&n(0)), Ok(2));
    }

    /// Any insertions and deletions, against a plain list of names, by two whose entries meet.
    #[test]
    fn as_a_list_has_it() {
        let mut r = 88172645463325252u64;
        let mut rnd = |m: u32| {
            r ^= r << 13;
            r ^= r >> 7;
            r ^= r << 17;
            ((r >> 9) % m as u64) as u32
        };
        for _ in 0..400 {
            let mut both: BTreeSet<String> = BTreeSet::new();
            let start = both.clone();
            let mut sides = Vec::new();
            for who in 0..2 {
                let mut map = start.clone();
                let mut a = Axis::default();
                let mut list: Vec<Line> = (0..60).map(n).collect();
                for step in 0..rnd(12) {
                    let (i, k) = (rnd(30), 1 + rnd(5));
                    let id = format!("{who}.{step}");
                    let e = if rnd(2) == 0 {
                        let e = a.insert(i, k, &id);
                        let new: Vec<Line> = (i..i + k).map(|j| a.line(j)).collect();
                        list.splice(i as usize..i as usize, new);
                        e
                    } else {
                        list.drain(i as usize..(i + k) as usize);
                        a.delete(i, k, &id)
                    };
                    map.extend(e.put);
                    e.out.iter().for_each(|x| assert!(map.remove(x), "{x}"));
                    let back = Axis::read(map.iter().map(String::as_str));
                    assert_eq!((&back.gone, &back.ins, &back.runs), (&a.gone, &a.ins, &a.runs));
                    for (i, l) in list.iter().enumerate().take(40) {
                        assert_eq!((&a.line(i as u32), a.index(l)), (l, Ok(i as u32)));
                    }
                    assert!(list.windows(2).all(|w| w[0] < w[1]), "{list:?}");
                }
                both.extend(map.clone());
                sides.push(list);
            }
            // what either has of the file's and both put in, in the one order
            let all = Axis::read(both.iter().map(String::as_str));
            let mut last = None;
            for i in 0..80 {
                let l = all.line(i);
                assert_eq!(all.index(&l), Ok(i));
                assert!(last.as_ref().is_none_or(|p| *p < l));
                last = Some(l);
            }
            for l in sides.iter().flatten().filter(|l| l.in_file().is_none()) {
                assert!(all.index(l).is_ok());
            }
        }
    }
}
