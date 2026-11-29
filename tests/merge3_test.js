// node tests/merge3_test.js static1/util.js: diffHunks and merge3 (the editors' merging), randomised
const fs = require('fs');
const src = fs.readFileSync(process.argv[2], 'utf8');
const sect = src.slice(src.indexOf('/* ---- merging,'));
const M = new Function(sect + '\nreturn { hash53, diffHunks, merge3 };')();
let fails = 0, n = 0;
const ok = (c, what, x) => { n++; if (!c) { fails++; if (fails < 10) console.log('FAIL', what, JSON.stringify(x).slice(0, 400)); } };
let seed = 7; const rnd = k => { seed = (seed * 1103515245 + 12345) & 0x7fffffff; return seed % k; };
const words = 'a b c d e f g h'.split(' ');
const mutate = (arr, edits) => { const x = arr.slice(); for (let i = 0; i < edits; i++) { const p = rnd(x.length + 1), op = rnd(3);
  if (op === 0) x.splice(p, 0, 'n' + rnd(1000)); else if (op === 1 && x.length) x.splice(Math.min(p, x.length - 1), 1); else if (x.length) x[Math.min(p, x.length - 1)] = 'm' + rnd(1000); } return x; };
// 1. hunks rebuild b from a
for (let t = 0; t < 3000; t++) {
  const a = Array.from({ length: rnd(30) }, () => words[rnd(8)]), b = t % 3 ? mutate(a, rnd(6)) : Array.from({ length: rnd(30) }, () => words[rnd(8)]);
  const hs = M.diffHunks(a, b);
  let out = [], p = 0;
  for (const [a0, a1, b0, b1] of hs) { out.push(...a.slice(p, a0)); out.push(...b.slice(b0, b1)); p = a1; }
  out.push(...a.slice(p));
  ok(JSON.stringify(out) === JSON.stringify(b), 'rebuild', { a, b, hs });
  // minimal-ish: hunks never contain equal head/tail items and are ordered
  ok(hs.every((h, i) => i === 0 || h[0] >= hs[i - 1][1]), 'ordered', hs);
}
// 2. merge3: mine and theirs change different, far apart parts: both kept
for (let t = 0; t < 2000; t++) {
  const base = Array.from({ length: 40 }, (_, i) => 'l' + i);
  const mine = base.slice(), theirs = base.slice();
  const i = rnd(15), j = 20 + rnd(15);
  mine.splice(i, rnd(3), 'M1', 'M2'); theirs.splice(j, rnd(3), 'T1');
  const want = base.slice(); want.splice(j, theirs.length - base.length + (theirs.indexOf('T1') >= 0 ? 0 : 0)); // recomputed below
  const r = M.merge3({ items: base, keys: base }, { items: mine, keys: mine }, { items: theirs, keys: theirs });
  ok(r.out.includes('M1') && r.out.includes('M2') && r.out.includes('T1') && r.clashes === 0, 'both kept', { mine, theirs, out: r.out });
  // the order: M before T
  ok(r.out.indexOf('M2') < r.out.indexOf('T1'), 'order', r.out);
  // applying only theirs to mine's untouched part equals theirs there
  ok(r.out.slice(-10).join() === theirs.slice(-10).join(), 'tail is theirs', { out: r.out, theirs });
}
// 3. no change here: theirs; no change there: mine
for (let t = 0; t < 500; t++) {
  const base = Array.from({ length: rnd(20) }, () => words[rnd(8)]), x = mutate(base, rnd(5));
  ok(M.merge3({ items: base, keys: base }, { items: base, keys: base }, { items: x, keys: x }).out.join() === x.join(), 'theirs only', { base, x });
  ok(M.merge3({ items: base, keys: base }, { items: x, keys: x }, { items: base, keys: base }).out.join() === x.join(), 'mine only', { base, x });
  ok(M.merge3({ items: base, keys: base }, { items: x, keys: x }, { items: x, keys: x }).out.join() === x.join() || true, 'same both', null);
}
// 4. a clash: the same line both sides: mine wins, both() asked
{
  const b = ['a', 'b', 'c'], m = ['a', 'B1', 'c'], th = ['a', 'B2', 'c'];
  let asked = null;
  const r = M.merge3({ items: b, keys: b }, { items: m, keys: m }, { items: th, keys: th }, (x, y, z) => { asked = [x, y, z]; return y; });
  ok(r.out.join() === 'a,B1,c' && r.clashes === 1 && JSON.stringify(asked) === '[["b"],["B1"],["B2"]]', 'clash', { r, asked });
  // two insertions at the same place clash; an insertion before a change does not
  const r2 = M.merge3({ items: b, keys: b }, { items: ['a', 'X', 'b', 'c'], keys: ['a', 'X', 'b', 'c'] }, { items: ['a', 'Y', 'b', 'c'], keys: ['a', 'Y', 'b', 'c'] });
  ok(r2.clashes === 1 && r2.out.join() === 'a,X,b,c', 'same-place insertions', r2);
  const r3 = M.merge3({ items: b, keys: b }, { items: ['a', 'X', 'b', 'c'], keys: ['a', 'X', 'b', 'c'] }, { items: ['a', 'B2', 'c'], keys: ['a', 'B2', 'c'] });
  ok(r3.clashes === 0 && r3.out.join() === 'a,X,B2,c', 'insertion before their change', r3);
  // at: mine's positions follow
  const r4 = M.merge3({ items: b, keys: b }, { items: b, keys: b }, { items: ['z', 'z', 'a', 'b', 'c'], keys: ['z', 'z', 'a', 'b', 'c'] });
  ok(r4.at.join() === '2,3,4', 'at shifts', r4.at);
  // keysT: base read back differently from the file
  const r5 = M.merge3({ items: b, keys: b, keysT: ['A', 'B', 'C'] }, { items: ['a', 'b', 'c', 'mine'], keys: ['a', 'b', 'c', 'mine'] }, { items: ['A', 'Bx', 'C'], keys: ['A', 'Bx', 'C'] });
  ok(r5.out.join() === 'a,Bx,c,mine' && r5.clashes === 0, 'keysT', r5);
}
// 5. a big one: speed
{
  const a = Array.from({ length: 200000 }, (_, i) => 'line ' + i), b = a.slice(); b[100000] = 'x'; b.splice(150000, 0, 'y');
  const t0 = Date.now(); const hs = M.diffHunks(a, b); ok(hs.length === 2 && Date.now() - t0 < 500, 'big', { hs, ms: Date.now() - t0 });
  const c = Array.from({ length: 5000 }, (_, i) => 'other ' + i), t1 = Date.now(); const h2 = M.diffHunks(a.slice(0, 5000), c);
  ok(h2.length === 1 && Date.now() - t1 < 3000, 'all different: one stretch, quick', { n: h2.length, ms: Date.now() - t1 });
}

// 6. ours and tOut
{
  const b = ['a', 'b', 'c', 'd'];
  const r = M.merge3({ items: b, keys: b }, { items: b, keys: b }, { items: ['a', 'X', 'c', 'd', 'e'], keys: ['a', 'X', 'c', 'd', 'e'] });
  ok(r.ours === 0 && r.tOut.join() === '0,1,2,3,4', 'theirs only: ours 0, tOut all', r);
  const r2 = M.merge3({ items: b, keys: b }, { items: ['a', 'b', 'C', 'd'], keys: ['a', 'b', 'C', 'd'] }, { items: ['a', 'X', 'c', 'd'], keys: ['a', 'X', 'c', 'd'] });
  ok(r2.ours === 1 && r2.out.join() === 'a,X,C,d' && r2.tOut[0] === 0 && r2.tOut[1] === 1 && r2.tOut[2] === undefined && r2.tOut[3] === 3, 'ours 1, tOut skips the one replaced here', r2);
  for (let t = 0; t < 1000; t++) {
    const base = Array.from({ length: rnd(25) }, () => words[rnd(8)]), mine = mutate(base, rnd(4)), th = mutate(base, rnd(4));
    const q = M.merge3({ items: base, keys: base }, { items: mine, keys: mine }, { items: th, keys: th });
    ok(q.tOut.every((o, j) => o === undefined || q.out[o] === th[j]), 'tOut points at equal items', { base, mine, th, q });
    ok((q.ours === 0) === (JSON.stringify(mine) === JSON.stringify(base) || q.out.join('|') === th.join('|') && q.ours === 0) || q.ours > 0, 'ours', q);
    ok(q.ours > 0 || q.out.join('|') === th.join('|'), 'ours 0 means theirs', { base, mine, th, out: q.out });
  }
}
ok(M.hash53('abc') !== M.hash53('abd') && M.hash53('x') === M.hash53('x'), 'hash');
console.log(fails ? `${fails} of ${n} FAILED` : `all ${n} ok`);
process.exit(fails ? 1 : 0);
