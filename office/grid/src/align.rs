//! Another version of a file has cells, not what was done to them: rows and columns that were put
//! in or taken out are found by what is in the lines, so the room is told of them as that, and not
//! of every cell below being another one.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::atomic::Ordering;

use gridcraft_engine::formula::adjust::{Axis, Edit};
use gridcraft_engine::model::{Cell, Sheet, Workbook, EDIT_NEXT};

/// What is in a cell, for telling lines from each other: of a formula what does not change when
/// lines are put in.
fn mark(c: &Cell) -> Option<u64> {
    let mut h = DefaultHasher::new();
    match &c.formula {
        Some(f) => {
            1.hash(&mut h);
            for w in f.text.split_inclusive(|c: char| !c.is_alphanumeric()) {
                if w.chars().count() > 4 && !w.chars().any(|c| c.is_ascii_digit()) { w.hash(&mut h) } else { w.chars().last().filter(|c| !c.is_alphanumeric()).hash(&mut h) }
            }
        }
        None if c.value.is_empty() => return None,
        None => c.value.display().hash(&mut h),
    }
    Some(h.finish())
}

type Line = Vec<(u32, u64)>;

fn lines(s: &Sheet) -> Vec<Line> {
    let mut by: BTreeMap<u32, Line> = BTreeMap::new();
    for (at, c) in s.cells.iter() {
        if let Some(m) = mark(c) {
            by.entry(at.row).or_default().push((at.col, m));
        }
    }
    let n = by.keys().last().map_or(0, |n| n + 1);
    (0..n).map(|i| by.remove(&i).unwrap_or_default()).collect()
}

/// What speaks for a line being another: weights by the two.
type Votes = HashMap<(usize, usize), u32>;

/// The lines that are each other, in order: those the most speaks for. Between them by place.
fn pairs(a: usize, b: usize, votes: Votes, same: impl Fn(usize, usize) -> bool) -> Vec<Option<usize>> {
    let mut v: Vec<(usize, usize, u64)> = votes.into_iter().map(|((i, j), w)| (i, j, u64::from(w) * 4 + u64::from(i == j))).collect();
    v.sort_by_key(|x| (x.0, std::cmp::Reverse(x.1)));
    // the heaviest chain (a tree of the best that ends before each place)
    let mut best = vec![(0u64, usize::MAX); b + 1];
    let mut from = Vec::with_capacity(v.len());
    for (n, &(_, j, w)) in v.iter().enumerate() {
        let (mut top, mut k) = ((0, usize::MAX), j);
        while k > 0 {
            if best[k].0 > top.0 {
                top = best[k];
            }
            k &= k - 1;
        }
        from.push(top.1);
        let (now, mut k) = ((top.0 + w, n), j + 1);
        while k <= b {
            if now.0 > best[k].0 {
                best[k] = now;
            }
            k += k & k.wrapping_neg();
        }
    }
    let mut out = vec![None; b];
    let (mut n, mut k) = ((0, usize::MAX), b);
    while k > 0 {
        if best[k].0 > n.0 {
            n = best[k];
        }
        k &= k - 1;
    }
    let mut n = n.1;
    while n != usize::MAX {
        out[v[n].1] = Some(v[n].0);
        n = from[n];
    }
    // the same next to those
    let mut next = vec![usize::MAX; b + 1];
    for j in (0..b).rev() {
        next[j] = out[j].unwrap_or(next[j + 1]);
    }
    for j in 0..b {
        let i = if j == 0 { 0 } else { out[j - 1].map_or(usize::MAX, |i| i + 1) };
        if out[j].is_none() && i < a && i < next[j] && same(i, j) {
            out[j] = Some(i);
        }
    }
    let mut last = vec![None; b + 1];
    for j in 0..b {
        last[j + 1] = out[j].or(last[j]);
    }
    for j in (0..b).rev() {
        let i = if j + 1 == b { a } else { out[j + 1].unwrap_or(0) };
        if out[j].is_none() && i > 0 && last[j].is_none_or(|p| p < i - 1) && same(i - 1, j) {
            out[j] = Some(i - 1);
        }
    }
    out
}

/// By what is in few places in both.
fn rows(a: &[Line], b: &[Line]) -> Vec<Option<usize>> {
    let key = |l: &Line| {
        let mut h = DefaultHasher::new();
        l.iter().for_each(|x| x.1.hash(&mut h));
        h.finish()
    };
    let mut at: HashMap<u64, [Vec<usize>; 2]> = HashMap::new();
    let mut votes = Votes::new();
    for (n, ls) in [a, b].into_iter().enumerate() {
        for (i, l) in ls.iter().enumerate().filter(|l| !l.1.is_empty()) {
            for m in l.iter().map(|x| x.1).chain([key(l)]) {
                let v = &mut at.entry(m).or_default()[n];
                if v.len() < 5 && v.last() != Some(&i) {
                    v.push(i);
                }
            }
        }
    }
    for [x, y] in at.values().filter(|v| v.iter().all(|v| v.len() < 5)) {
        for i in x {
            for j in y {
                *votes.entry((*i, *j)).or_default() += if x.len() == 1 && y.len() == 1 { 4 } else { 1 };
            }
        }
    }
    for i in 0..a.len().min(b.len()) {
        if !a[i].is_empty() && a[i] == b[i] {
            *votes.entry((i, i)).or_default() += 1;
        }
    }
    pairs(a.len(), b.len(), votes, |i, j| key(&a[i]) == key(&b[j]))
}
/// By what is in the rows both have.
fn columns(a: &[Line], b: &[Line], rows: &[Option<usize>]) -> (Vec<Option<usize>>, usize) {
    let mut votes = Votes::new();
    let n = |l: &[Line]| l.iter().flatten().map(|x| x.0 as usize + 1).max().unwrap_or(0);
    let mut full = [HashSet::new(), HashSet::new()];
    for (j, i) in rows.iter().enumerate().filter_map(|(j, i)| Some((j, (*i)?))) {
        let (x, y) = (&a[i], &b[j]);
        for (n, l) in [x, y].into_iter().enumerate() {
            full[n].extend(l.iter().map(|x| x.0 as usize));
        }
        if x == y {
            x.iter().for_each(|(c, _)| *votes.entry((*c as usize, *c as usize)).or_default() += 1);
            continue;
        }
        for (c, m) in x.iter().take(500) {
            for (d, _) in y.iter().filter(|q| q.1 == *m).take(3) {
                *votes.entry((*c as usize, *d as usize)).or_default() += 1;
            }
        }
    }
    let (x, y) = (n(a), n(b));
    (pairs(x, y, votes, |i, j| !full[0].contains(&i) && !full[1].contains(&j)), x)
}

/// What was done to get from one to the other, from the end on.
fn edits(from: &[Option<usize>], olds: usize, axis: Axis) -> Vec<Edit> {
    let mut out = Vec::new();
    let (mut a, mut b) = (olds, from.len());
    let ends: Vec<(usize, usize)> = std::iter::once((usize::MAX, usize::MAX)).chain(from.iter().enumerate().filter_map(|(j, f)| f.map(|i| (i, j)))).collect();
    let mut last = true;
    for &(i, j) in ends.iter().rev() {
        let (i0, j0) = (i.wrapping_add(1), j.wrapping_add(1));
        let (x, y) = (a - i0, b - j0);
        let common = (i0 + x.min(y)) as u32;
        // what comes or goes at the end moves nothing
        if !last && x > y {
            out.push(Edit::Delete { axis, at: common, count: (x - y) as u32 });
        } else if !last && y > x {
            out.push(Edit::Insert { axis, at: common, count: (y - x) as u32 });
        }
        last = false;
        (a, b) = (i, j);
    }
    out
}

/// Says in `now` how its lines came from those of `was`.
pub fn align(was: &Workbook, now: &mut Workbook) {
    let mut all = Vec::new();
    for s in &now.sheets {
        let Some(o) = was.sheet_index(&s.name).map(|i| &was.sheets[i]) else { continue };
        let (a, b) = (lines(o), lines(s));
        if a == b {
            continue;
        }
        let r = rows(&a, &b);
        let (c, wide) = columns(&a, &b, &r);
        let (e, c) = (edits(&r, a.len(), Axis::Rows), edits(&c, wide, Axis::Cols));
        all.extend(e.into_iter().chain(c).map(|e| (EDIT_NEXT.fetch_add(1, Ordering::Relaxed), s.name.clone(), e)));
    }
    now.edits = std::sync::Arc::new(all);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_put_in_and_taken_out_are_found() {
        let l = |v: &[u64]| v.iter().map(|m| if *m == 0 { Line::new() } else { vec![(0, *m)] }).collect::<Vec<_>>();
        let of = |a: &[u64], b: &[u64]| edits(&rows(&l(a), &l(b)), a.len(), Axis::Rows);
        let (ins, del) = (|at, count| Edit::Insert { axis: Axis::Rows, at, count }, |at, count| Edit::Delete { axis: Axis::Rows, at, count });
        assert_eq!(of(&[1, 2, 3], &[1, 2, 3]), []);
        assert_eq!(of(&[1, 2, 3], &[1, 0, 2, 3]), [ins(1, 1)]);
        assert_eq!(of(&[1, 2, 3, 4], &[0, 1, 4]), [del(1, 2), ins(0, 1)]);
        assert_eq!(of(&[1, 2, 3], &[1, 9, 3]), []);
        assert_eq!(of(&[1, 2], &[1, 2, 5, 6]), []);
    }
}
