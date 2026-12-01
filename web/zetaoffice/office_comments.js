/* osada's office (Round 32), in LibreOffice's thread: a document's comments. They are the file's
   own (Writer's comments, Calc's notes, Impress's comments), so Word, Excel, PowerPoint and
   LibreOffice show them too. Here:

   - list: what osada's file page shows beside the ready-made view (its json part), each comment
     with a key that stays the same as long as the comment does (who wrote it and what: a date is
     kept differently by each format);
   - apply: what was said in osada's file page while nobody edited the file (comments.rs queues
     it), into the document: a comment on a text (found by its words and what is around them), on
     a cell, on a place of a slide; an answer; resolved, reopened, deleted;
   - merge: comments only someone else added, resolved or removed, into the document here when
     their save comes in (office_merge.js merges the content; a comment is not content there).

   Writer keeps answers as comments of their own (ParentName: in ODF files; LibreOffice does not
   write those it was given through its API as answers into Word's files). A cell has one note and
   a slide's comments keep no places in PowerPoint's files, so answers there go into the note's or
   the comment's own text, each on a line "— name: what they said". */
'use strict';

const OC = (() => {
  let zetajs, css;
  const init = z => { zetajs = z; css = z.uno.com.sun.star; };
  const plain = x => { try { return zetajs.fromAny(x); } catch (e) { return x; } };
  const msgOf = err => {
    let message = String((err && err.message) || err);
    try { const x = zetajs.catchUnoException(err); if (x && x.Message) message = x.Message; } catch (e) { /* not UNO's */ }
    return message;
  };

  /* ---- keys, dates, names ---- */
  function hash(s) {
    let h = 0x811c9dc5;
    for (let i = 0; i < s.length; i++) { h ^= s.charCodeAt(i); h = Math.imul(h, 0x01000193) >>> 0; }
    return h.toString(36);
  }
  // the same who and what twice: the second gets .1 (in the document's order)
  function keyed(list, raw, prefix) {
    const seen = new Map();
    for (const c of list) {
      const k = prefix + hash(raw(c));
      const n = seen.get(k) || 0;
      seen.set(k, n + 1);
      c.key = n ? k + '.' + n : k;
    }
    return list;
  }
  const pad = n => String(n).padStart(2, '0');
  function isoOf(t) {
    if (!t || !t.Year) return '';
    return `${t.Year}-${pad(t.Month)}-${pad(t.Day)}T${pad(t.Hours)}:${pad(t.Minutes)}:${pad(t.Seconds)}`;
  }
  function dtOf(ms) {
    const d = new Date(ms || Date.now());
    return new css.util.DateTime({ NanoSeconds: 0, Seconds: d.getUTCSeconds(), Minutes: d.getUTCMinutes(), Hours: d.getUTCHours(), Day: d.getUTCDate(), Month: d.getUTCMonth() + 1, Year: d.getUTCFullYear(), IsUTC: true });
  }
  const initialsOf = name => String(name || '').trim().split(/\s+/).map(p => p[0] || '').join('').slice(0, 4).toUpperCase();
  const colName = c => { let s = ''; for (let n = c + 1; n > 0; n = Math.floor((n - 1) / 26)) s = String.fromCharCode(65 + ((n - 1) % 26)) + s; return s; };
  const cellName = (c, r) => colName(c) + (r + 1);
  function cellAddr(name) {
    const m = /^\$?([A-Za-z]{1,3})\$?(\d{1,7})$/.exec(String(name || '').trim());
    if (!m) return null;
    let c = 0;
    for (const ch of m[1].toUpperCase()) c = c * 26 + (ch.charCodeAt(0) - 64);
    return { col: c - 1, row: Number(m[2]) - 1 };
  }
  const norm = s => String(s || '').replace(/\s+/g, ' ').trim();

  /* a note's or a slide comment's text: the first author's, then the answers ("— name: ...") */
  const ANSWER = /\n— ([^\n:]{1,80}): /;
  function thread(author, text) {
    const parts = String(text || '').split(ANSWER);
    const replies = [];
    for (let i = 1; i + 1 < parts.length; i += 2) replies.push({ author: parts[i], text: parts[i + 1] });
    return { text: parts[0], replies };
  }
  const answer = (op, text) => `${text}\n— ${String(op.name || op.by || '?').replace(/[\n:]/g, ' ').slice(0, 80)}: ${op.text}`;

  /* ================= text documents ================= */
  function textList(doc) {
    const out = [];
    const en = doc.getTextFields().createEnumeration();
    while (en.hasMoreElements()) {
      const f = plain(en.nextElement());
      try { if (!f.supportsService('com.sun.star.text.textfield.Annotation')) continue; } catch (e) { continue; }
      const g = n => { try { return plain(f.getPropertyValue(n)); } catch (e) { return undefined; } };
      let quote = '';
      try { quote = f.getAnchor().getString(); } catch (e) { /* none */ }
      out.push({ obj: f, author: g('Author') || '', initials: g('Initials') || '', at: isoOf(g('DateTimeValue')), text: g('Content') || '', resolved: !!g('Resolved'), name: g('Name') || '', parentName: g('ParentName') || '', quote: quote.slice(0, 300) });
    }
    keyed(out, c => c.author + '\u0001' + c.text, 'k');
    const byName = new Map(out.filter(c => c.name).map(c => [c.name, c.key]));
    for (const c of out) c.parent = (c.parentName && byName.get(c.parentName)) || null;
    return out;
  }
  /* the text a comment made in the view is on: its words, the occurrence with the same words
     around it (the view's text has its lines and pages, the document its paragraphs) */
  function findQuote(doc, a) {
    const q = norm(a.quote);
    if (!q) return null;
    const tries = [q];
    const first = norm(String(a.quote).split('\n')[0]);
    if (first && first !== q) tries.push(first);
    const words = q.split(' ');
    if (words.length > 6) tries.push(words.slice(0, 6).join(' '));
    const before = norm(a.before).slice(-20), after = norm(a.after).slice(0, 20);
    for (const t of tries) {
      const sd = doc.createSearchDescriptor();
      sd.setSearchString(t.slice(0, 250));
      try { sd.setPropertyValue('SearchCaseSensitive', true); } catch (e) { /* as it is */ }
      let all = null;
      try { all = plain(doc.findAll(sd)); } catch (e) { all = null; }
      const n = all ? all.getCount() : 0;
      if (!n) continue;
      if (n === 1 || (!before && !after)) return plain(all.getByIndex(0));
      let best = null, bestScore = -1;
      for (let i = 0; i < Math.min(n, 200); i++) {
        const r = plain(all.getByIndex(i));
        let score = 0;
        if (before) { try { const c = r.getText().createTextCursorByRange(r.getStart()); c.goLeft(before.length + 2, true); if (norm(c.getString()).endsWith(before)) score += 2; } catch (e) { /* the start */ } }
        if (after) { try { const c = r.getText().createTextCursorByRange(r.getEnd()); c.goRight(after.length + 2, true); if (norm(c.getString()).startsWith(after)) score += 2; } catch (e) { /* the end */ } }
        if (score > bestScore) { best = r; bestScore = score; }
      }
      return best;
    }
    return null;
  }
  function newAnnotation(doc, op, content) {
    const f = plain(doc.createInstance('com.sun.star.text.textfield.Annotation'));
    f.setPropertyValue('Author', op.name || op.by || '');
    f.setPropertyValue('Initials', initialsOf(op.name || op.by));
    f.setPropertyValue('Content', content);
    try { f.setPropertyValue('DateTimeValue', dtOf(op.at)); } catch (e) { /* undated */ }
    return f;
  }
  const keyOf = (doc, f) => { const c = textList(doc).find(x => zetajs.sameUnoObject(x.obj, f)); return c ? c.key : ''; };
  function textAdd(doc, op) {
    const a = op.anchor || {};
    const range = findQuote(doc, a);
    // not found (the text changed meanwhile): at the start, with the words it was about
    const f = newAnnotation(doc, op, range ? op.text : (a.quote ? `“${norm(a.quote).slice(0, 120)}” ${op.text}` : op.text));
    if (range) {
      // over the words, through a cursor (a range findAll gave makes Writer put it at a point and
      // say "no SwTextAttr inserted?")
      const text = range.getText();
      const c = text.createTextCursorByRange(range.getStart());
      c.gotoRange(range.getEnd(), true);
      try { text.insertTextContent(c, f, true); } catch (e) {
        let placed = false;
        try { f.getAnchor(); placed = true; } catch (e2) { placed = false; }
        if (!placed) text.insertTextContent(range.getStart(), f, false);
      }
    } else doc.getText().insertTextContent(doc.getText().getStart(), f, false);
    return keyOf(doc, f);
  }
  function textReply(doc, c, op) {
    // the comment answered needs a name (comments on a point have none)
    let parent = c.name;
    if (!parent) {
      try { c.obj.setPropertyValue('Name', 'osada-' + hash(c.key + op.id)); parent = plain(c.obj.getPropertyValue('Name')) || ''; } catch (e) { parent = ''; }
    }
    const f = newAnnotation(doc, op, op.text);
    if (parent) f.setPropertyValue('ParentName', parent);
    const r = plain(c.obj.getAnchor());
    r.getText().insertTextContent(r.getEnd(), f, false);
    return keyOf(doc, f);
  }
  const threadOf = (list, c) => [c, ...list.filter(x => x.parent === c.key)];
  function textApply(doc, ops, made) {
    const done = [], failed = [];
    const ok = (id, key) => { done.push([id, key]); if (key) made.set(id, key); };
    for (const op of ops) {
      try {
        if (op.kind === 'add') { ok(op.id, textAdd(doc, op)); continue; }
        const list = textList(doc);
        const target = made.get(op.target) || op.target;
        const c = list.find(x => x.key === target);
        if (!c) {
          // what it answered is gone (changed, removed meanwhile): the answer stays, on its own
          if (op.kind === 'reply') { ok(op.id, textAdd(doc, { ...op, anchor: {} })); continue; }
          failed.push([op.id, 'that comment is not in the file any more']);
          continue;
        }
        if (op.kind === 'reply') ok(op.id, textReply(doc, c, op));
        else if (op.kind === 'resolve' || op.kind === 'reopen') {
          for (const x of threadOf(list, c)) { try { x.obj.setPropertyValue('Resolved', op.kind === 'resolve'); } catch (e) { /* older */ } }
          ok(op.id, c.key);
        } else if (op.kind === 'delete') {
          for (const x of threadOf(list, c).reverse()) x.obj.dispose();
          ok(op.id, '');
        } else failed.push([op.id, 'unknown']);
      } catch (e) { failed.push([op.id, msgOf(e)]); }
    }
    return { done, failed };
  }

  /* ================= spreadsheets: a note per cell ================= */
  // a note's text: through its shape (a note read from an Excel file has none until it is shown,
  // and its own text is empty until then)
  function noteText(a) {
    try { return plain(a.getAnnotationShape()).getString(); } catch (e) { /* none */ }
    try { return a.getString(); } catch (e) { return ''; }
  }
  function sheetList(doc) {
    const out = [];
    const sheets = plain(doc.getSheets());
    for (let i = 0; i < sheets.getCount(); i++) {
      const sh = plain(sheets.getByIndex(i)), name = sh.getName();
      const an = plain(sh.getAnnotations());
      for (let j = 0; j < an.getCount(); j++) {
        const a = plain(an.getByIndex(j)), p = a.getPosition();
        let author = '', at = '';
        try { author = a.getAuthor(); } catch (e) { /* none */ }
        try { at = a.getDate(); } catch (e) { /* none */ }
        const cell = cellName(p.Column, p.Row);
        out.push({ key: name + '!' + cell, sheet: name, cell, sheetIndex: i, index: j, col: p.Column, row: p.Row, author, at, full: noteText(a), obj: a, notes: an });
      }
    }
    return out;
  }
  // the grid of each sheet osada's view shows (LibreOffice's web page of it): visible sheets, from
  // the used area's first cell to its last, without hidden rows and columns
  function sheetGrid(doc) {
    const out = [];
    const sheets = plain(doc.getSheets());
    for (let i = 0; i < sheets.getCount(); i++) {
      const sh = plain(sheets.getByIndex(i));
      let shown = true;
      try { shown = plain(sh.getPropertyValue('IsVisible')) !== false; } catch (e) { /* shown */ }
      if (!shown) continue;
      const cur = plain(sh.createCursor());
      cur.gotoStartOfUsedArea(false);
      const a = cur.getRangeAddress();
      cur.gotoEndOfUsedArea(false);
      const b = cur.getRangeAddress();
      const g = { name: sh.getName(), c0: a.StartColumn, r0: a.StartRow, c1: b.EndColumn, r1: b.EndRow, hiddenRows: [], hiddenCols: [] };
      try {
        const vis = plain(plain(sh.getCellRangeByPosition(g.c0, g.r0, g.c1, g.r1)).queryVisibleCells());
        const rows = new Set(), cols = new Set();
        for (const ad of vis.getRangeAddresses()) {
          for (let r = ad.StartRow; r <= ad.EndRow; r++) rows.add(r);
          for (let c = ad.StartColumn; c <= ad.EndColumn; c++) cols.add(c);
        }
        for (let r = g.r0; r <= g.r1; r++) if (!rows.has(r)) g.hiddenRows.push(r);
        for (let c = g.c0; c <= g.c1; c++) if (!cols.has(c)) g.hiddenCols.push(c);
      } catch (e) { /* all shown */ }
      out.push(g);
    }
    return out;
  }
  function setNote(doc, n, text) {
    try {
      plain(n.obj.getAnnotationShape()).setString(text);
      if (noteText(n.obj) === text) return;
    } catch (e) { /* the other way */ }
    n.obj.setString(text);
  }
  function sheetApply(doc, ops, made, asUser) {
    const done = [], failed = [];
    const ok = (id, key) => { done.push([id, key]); if (key) made.set(id, key); };
    for (const op0 of ops) {
      const op = { ...op0, target: made.get(op0.target) || op0.target };
      try {
        const list = sheetList(doc);
        if (op.kind === 'add') {
          const a = op.anchor || {};
          const sheets = plain(doc.getSheets());
          let sh = null, si = 0;
          for (let i = 0; i < sheets.getCount(); i++) { const s = plain(sheets.getByIndex(i)); if (s.getName() === a.sheet) { sh = s; si = i; break; } }
          const ad = cellAddr(a.cell);
          if (!sh || !ad) { failed.push([op.id, 'no such cell']); continue; }
          const key = sh.getName() + '!' + cellName(ad.col, ad.row);
          const had = list.find(x => x.key === key);
          if (had) setNote(doc, had, answer(op, had.full));
          else asUser(op.name || op.by, () => plain(sh.getAnnotations()).insertNew(new css.table.CellAddress({ Sheet: si, Column: ad.col, Row: ad.row }), op.text));
          ok(op.id, key);
          continue;
        }
        const n = list.find(x => x.key === op.target);
        if (!n) { failed.push([op.id, 'that note is not in the file any more']); continue; }
        if (op.kind === 'reply') { setNote(doc, n, answer(op, n.full)); ok(op.id, n.key); }
        else if (op.kind === 'resolve' || op.kind === 'delete') { n.notes.removeByIndex(n.index); ok(op.id, ''); }
        else ok(op.id, n.key);   // reopen: a note has no such state
      } catch (e) { failed.push([op.id, msgOf(e)]); }
    }
    return { done, failed };
  }

  /* ================= presentations and drawings: comments on a page ================= */
  function slideList(doc) {
    const out = [];
    const pages = plain(doc.getDrawPages());
    for (let i = 0; i < pages.getCount(); i++) {
      const pg = plain(pages.getByIndex(i));
      let en = null;
      try { en = plain(pg.createAnnotationEnumeration()); } catch (e) { continue; }
      while (en.hasMoreElements()) {
        const a = plain(en.nextElement());
        let pos = { X: 0, Y: 0 }, author = '', at = '', full = '';
        try { pos = a.Position; } catch (e) { /* none */ }
        try { author = a.Author; } catch (e) { /* none */ }
        try { at = isoOf(a.DateTime); } catch (e) { /* none */ }
        try { full = a.TextRange.getString(); } catch (e) { /* none */ }
        out.push({ page: i + 1, x: pos.X, y: pos.Y, author, at, full, obj: a, pg });
      }
    }
    // the key: the comment itself, not its answers (they come into its text)
    return keyed(out, c => c.page + '\u0001' + c.author + '\u0001' + thread(c.author, c.full).text, 's');
  }
  function slideApply(doc, ops, made) {
    const done = [], failed = [];
    const ok = (id, key) => { done.push([id, key]); if (key) made.set(id, key); };
    for (const op0 of ops) {
      const op = { ...op0, target: made.get(op0.target) || op0.target };
      try {
        if (op.kind === 'add') {
          const a = op.anchor || {};
          const pages = plain(doc.getDrawPages());
          const i = Math.min(Math.max((Number(a.page) || 1) - 1, 0), pages.getCount() - 1);
          const pg = plain(pages.getByIndex(i));
          const c = plain(pg.createAndInsertAnnotation());
          c.Position = new css.geometry.RealPoint2D({ X: Number(a.x) || 0, Y: Number(a.y) || 0 });
          c.Author = op.name || op.by || '';
          try { c.Initials = initialsOf(op.name || op.by); } catch (e) { /* older */ }
          try { c.DateTime = dtOf(op.at); } catch (e) { /* undated */ }
          c.TextRange.setString(op.text);
          const mine = slideList(doc).find(x => zetajs.sameUnoObject(x.obj, c));
          ok(op.id, mine ? mine.key : '');
          continue;
        }
        const c = slideList(doc).find(x => x.key === op.target);
        if (!c) { failed.push([op.id, 'that comment is not in the file any more']); continue; }
        if (op.kind === 'reply') {
          c.obj.TextRange.setString(answer(op, c.full));
          const now = slideList(doc).find(x => zetajs.sameUnoObject(x.obj, c.obj));
          ok(op.id, now ? now.key : '');
        } else if (op.kind === 'resolve' || op.kind === 'delete') { c.pg.removeAnnotation(c.obj); ok(op.id, ''); }
        else ok(op.id, c.key);
      } catch (e) { failed.push([op.id, msgOf(e)]); }
    }
    return { done, failed };
  }

  /* ================= for the view: the json part ================= */
  function list(doc, kind) {
    if (kind === 'text') {
      return { v: 1, kind, comments: textList(doc).map(c => ({ key: c.key, author: c.author, initials: c.initials, at: c.at, text: c.text, resolved: c.resolved, parent: c.parent, quote: c.quote })) };
    }
    if (kind === 'sheet') {
      return {
        v: 1, kind, grid: sheetGrid(doc),
        comments: sheetList(doc).map(n => { const t = thread(n.author, n.full); return { key: n.key, author: n.author, at: n.at, text: t.text, replies: t.replies, where: { sheet: n.sheet, cell: n.cell } }; }),
      };
    }
    if (kind === 'slides' || kind === 'draw') {
      return { v: 1, kind, comments: slideList(doc).map(c => { const t = thread(c.author, c.full); return { key: c.key, author: c.author, at: c.at, text: t.text, replies: t.replies, where: { page: c.page, x: c.x, y: c.y } }; }) };
    }
    return { v: 1, kind, comments: [] };
  }

  /* what osada's file page said, into the document. `made`: the keys of comments this page made
     from waiting ones (op id → key), for answers to them. asUser(name, f): f with LibreOffice's
     user named so (a note's author is LibreOffice's user's) */
  function apply(doc, kind, ops, made, asUser) {
    if (kind === 'text') return textApply(doc, ops, made);
    if (kind === 'sheet') return sheetApply(doc, ops, made, asUser);
    if (kind === 'slides' || kind === 'draw') return slideApply(doc, ops, made);
    return { done: [], failed: ops.map(o => [o.id, 'no comments in this kind of file']) };
  }

  /* ================= merging: comments only someone else changed ================= */
  // the model's comments (office_merge.js keeps them with the rest)
  function model(doc, kind) {
    if (kind === 'text') {
      return textList(doc).map(c => {
        let before = '', after = '';
        try { const r = c.obj.getAnchor(); const a = r.getText().createTextCursorByRange(r.getStart()); a.goLeft(30, true); before = a.getString(); const b = r.getText().createTextCursorByRange(r.getEnd()); b.goRight(30, true); after = b.getString(); } catch (e) { /* the edges */ }
        return { key: c.key, sig: c.key + '|' + c.resolved + '|' + c.parent, author: c.author, initials: c.initials, at: c.at, text: c.text, resolved: c.resolved, parent: c.parent, quote: c.quote, before, after };
      });
    }
    if (kind === 'sheet') return sheetList(doc).map(n => ({ key: n.key, sig: n.key + '|' + n.full, author: n.author, full: n.full, sheet: n.sheet, cell: n.cell }));
    if (kind === 'slides' || kind === 'draw') return slideList(doc).map(c => ({ key: c.key, sig: c.key + '|' + c.full, author: c.author, at: c.at, full: c.full, page: c.page, x: c.x, y: c.y }));
    return [];
  }
  const opOf = c => ({ id: 'm' + c.key, name: c.author, at: c.at ? Date.parse(c.at + 'Z') || Date.now() : Date.now() });
  /* B, M, T: the comments of base, mine (before the content's merge) and theirs; `mine` the
     document here after it. A comment only they added, changed or removed: theirs here */
  function merge(mine, kind, B, M, T, stats, asUser) {
    if (!B || !M || !T) return;
    const by = list => new Map(list.map(c => [c.key, c]));
    const b = by(B), m = by(M), t = by(T);
    if (kind === 'text') {
      const now = () => by(textList(mine));
      let cur = now();
      // theirs only: added (and not carried with their paragraph), its resolved state changed
      const order = T.filter(c => !c.parent).concat(T.filter(c => c.parent));
      for (const c of order) {
        if (b.has(c.key) || m.has(c.key)) continue;
        if (cur.has(c.key)) continue;
        try {
          const op = { ...opOf(c), text: c.text };
          const p = c.parent && cur.get(c.parent);
          if (p) textReply(mine, p, op);
          else textAdd(mine, { ...op, anchor: { quote: c.quote, before: c.before, after: c.after } });
          if (c.resolved) { const x = now().get(c.key); if (x) x.obj.setPropertyValue('Resolved', true); }
          stats.comments++;
          cur = now();
        } catch (e) { stats.clashes++; }
      }
      for (const c of T) {
        const was = b.get(c.key), here = cur.get(c.key), mm = m.get(c.key);
        if (was && here && mm && c.resolved !== was.resolved && mm.resolved === was.resolved && here.resolved !== c.resolved) {
          try { here.obj.setPropertyValue('Resolved', c.resolved); stats.comments++; } catch (e) { stats.clashes++; }
        }
      }
      // removed by them, unchanged here
      for (const c of B) {
        if (t.has(c.key) || !m.has(c.key)) continue;
        const here = cur.get(c.key);
        if (here) { try { here.obj.dispose(); stats.comments++; } catch (e) { stats.clashes++; } }
      }
      return;
    }
    if (kind === 'sheet') {
      // by cell: theirs where only they changed it
      const cells = new Set([...b.keys(), ...m.keys(), ...t.keys()]);
      for (const key of cells) {
        const bv = b.get(key), mv = m.get(key), tv = t.get(key);
        const bs = bv ? bv.full : null, ms = mv ? mv.full : null, ts = tv ? tv.full : null;
        if (ts === bs || ts === ms) continue;
        if (ms !== bs) { stats.clashes++; continue; }
        try {
          const here = sheetList(mine).find(x => x.key === key);
          if (ts === null) { if (here) here.notes.removeByIndex(here.index); }
          else if (here) setNote(mine, here, ts);
          else {
            const sheets = plain(mine.getSheets());
            const ad = cellAddr(tv.cell);
            for (let i = 0; i < sheets.getCount(); i++) {
              const s = plain(sheets.getByIndex(i));
              if (s.getName() === tv.sheet && ad) { asUser(tv.author, () => plain(s.getAnnotations()).insertNew(new css.table.CellAddress({ Sheet: i, Column: ad.col, Row: ad.row }), ts)); break; }
            }
          }
          stats.comments++;
        } catch (e) { stats.clashes++; }
      }
      return;
    }
    if (kind === 'slides' || kind === 'draw') {
      // by comment: theirs where only they changed it (added, answered, removed)
      const keys = new Set([...b.keys(), ...m.keys(), ...t.keys()]);
      for (const key of keys) {
        const bv = b.get(key), mv = m.get(key), tv = t.get(key);
        const bs = bv ? bv.full : null, ms = mv ? mv.full : null, ts = tv ? tv.full : null;
        if (ts === bs || ts === ms) continue;
        if (ms !== bs) { stats.clashes++; continue; }
        try {
          const here = slideList(mine).find(x => x.key === key);
          if (ts === null) { if (here) here.pg.removeAnnotation(here.obj); }
          else if (here) here.obj.TextRange.setString(ts);
          else {
            const pages = plain(mine.getDrawPages());
            if (tv.page - 1 >= pages.getCount()) { stats.clashes++; continue; }
            const a = plain(plain(pages.getByIndex(tv.page - 1)).createAndInsertAnnotation());
            a.Position = new css.geometry.RealPoint2D({ X: tv.x, Y: tv.y });
            a.Author = tv.author;
            try { a.DateTime = dtOf(opOf(tv).at); } catch (e) { /* undated */ }
            a.TextRange.setString(ts);
          }
          stats.comments++;
        } catch (e) { stats.clashes++; }
      }
    }
  }

  /* the page's side panel (Round 33): the document where a comment is (its words, its cell, its
     slide) */
  function show(doc, kind, key) {
    const ctrl = doc.getCurrentController();
    if (kind === 'text') {
      const c = textList(doc).find(x => x.key === key);
      if (!c) return false;
      plain(ctrl.getViewCursor()).gotoRange(plain(c.obj.getAnchor()).getStart(), false);
      return true;
    }
    if (kind === 'sheet') {
      const n = sheetList(doc).find(x => x.key === key);
      if (!n) return false;
      const sh = plain(plain(doc.getSheets()).getByIndex(n.sheetIndex));
      ctrl.setActiveSheet(sh);
      ctrl.select(sh.getCellRangeByName(n.cell));
      return true;
    }
    if (kind === 'slides' || kind === 'draw') {
      const c = slideList(doc).find(x => x.key === key);
      if (!c) return false;
      ctrl.setCurrentPage(c.pg);
      return true;
    }
    return false;
  }

  return { init, list, apply, model, merge, thread, hash, cellAddr, show };
})();
