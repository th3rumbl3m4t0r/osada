/* osada's office (Round 28), in LibreOffice's thread: what someone else saved goes into the
   document open here, in place, as the quick editors do (static1/edit.js autosave, util.js merge3):
   spreadsheets by sheet, row and cell (content and formatting), text documents by paragraph and
   table, presentations and drawings by slide and shape. Where both changed the same place, the
   change made here wins. Nothing is reloaded, so the view, the cursor and the undo stay (the
   changes from elsewhere are one undo step).

   A document's model: a list of keys per level, as LibreOffice reads the file, compared with the
   same list made when the two copies last agreed (the base: the document as saved from here, or
   as last merged). */
'use strict';

/* ---- diffHunks: static1/util.js's (Myers), verbatim ---- */
function diffHunks(a, b, limit) {
  const hunks = [];
  let s = 0, ea = a.length, eb = b.length;
  while (s < ea && s < eb && a[s] === b[s]) s++;
  while (ea > s && eb > s && a[ea - 1] === b[eb - 1]) { ea--; eb--; }
  if (s === ea && s === eb) return hunks;
  const N = ea - s, M = eb - s, runs = [];
  if (N && M) {
    const max = Math.min(N + M, limit || 2000), off = max + 1, V = new Int32Array(2 * max + 3), trace = [];
    let D = -1;
    for (let d = 0; d <= max && D < 0; d++) {
      for (let k = -d; k <= d; k += 2) {
        let x = k === -d || (k !== d && V[off + k - 1] < V[off + k + 1]) ? V[off + k + 1] : V[off + k - 1] + 1, y = x - k;
        while (x < N && y < M && a[s + x] === b[s + y]) { x++; y++; }
        V[off + k] = x;
        if (x >= N && y >= M) { D = d; break; }
      }
      trace.push(V.slice(off - d, off + d + 1));
    }
    if (D >= 0) {
      let x = N, y = M;
      for (let d = D; d > 0; d--) {
        const P = trace[d - 1], k = x - y, at = j => P[j + d - 1];
        const down = k === -d || (k !== d && at(k - 1) < at(k + 1));
        const pk = down ? k + 1 : k - 1, px = at(pk), py = px - pk;
        const mx = down ? px : px + 1, my = mx - k;
        if (x > mx) runs.push([mx, my, x - mx]);
        x = px; y = py;
      }
      if (x > 0) runs.push([0, 0, x]);
      runs.reverse();
    }
  }
  let pa = 0, pb = 0;
  for (const [x, y, n] of runs.concat([[N, M, 0]])) {
    if (x > pa || y > pb) hunks.push([s + pa, s + x, s + pb, s + y]);
    pa = x + n; pb = y + n;
  }
  return hunks;
}

/* ---- plan3: merge3's grouping (util.js), as the changes to make here: each stretch theirs changed,
   as {m0, m1: mine's items there, t0, t1: theirs', b0, b1: the base's, both: mine changed it too} ---- */
function plan3(base, mine, theirs) {
  const hs = diffHunks(base, mine).map(x => ({ a0: x[0], a1: x[1], b0: x[2], b1: x[3], m: true }))
    .concat(diffHunks(base, theirs).map(x => ({ a0: x[0], a1: x[1], b0: x[2], b1: x[3], m: false })))
    .sort((x, y) => x.a0 - y.a0 || (x.a1 - x.a0) - (y.a1 - y.a0));
  const ops = [];
  let dm = 0, dt = 0;
  for (let i = 0; i < hs.length;) {
    const g = [hs[i++]], s = g[0].a0;
    let e = g[0].a1;
    while (i < hs.length && (hs[i].a0 < e || (hs[i].a0 === e && s === e && hs[i].a1 === hs[i].a0))) { e = Math.max(e, hs[i].a1); g.push(hs[i++]); }
    let gm = 0, gt = 0, nm = 0, nt = 0;
    for (const x of g) {
      const d = (x.b1 - x.b0) - (x.a1 - x.a0);
      if (x.m) { nm++; gm += d; } else { nt++; gt += d; }
    }
    if (nt) ops.push({ b0: s, b1: e, m0: s + dm, m1: e + dm + gm, t0: s + dt, t1: e + dt + gt, both: nm > 0 });
    dm += gm; dt += gt;
  }
  return ops;
}

const OM = (() => {
  let zetajs, css, ctx;
  const init = (z, c) => { zetajs = z; css = z.uno.com.sun.star; ctx = c; };
  const pv = (Name, Value) => new css.beans.PropertyValue({ Name, Value });

  /* property values as they are (wrapped: their exact UNO types), and a stable text of them */
  function sigOf(v) {
    if (v === undefined || v === null) return '';
    if (typeof v !== 'object') return String(v);
    if (Array.isArray(v)) return '[' + v.map(sigOf).join(',') + ']';
    if ('type' in v && 'val' in v) return sigOf(v.val);   // a wrapped any
    if ('value' in v && typeof v.value === 'number') return 'e' + v.value;   // an enum's member
    const ks = Object.keys(v).sort();
    if (!ks.length) { try { return String(v); } catch (e) { return '?'; } }
    return '{' + ks.map(k => k + ':' + sigOf(v[k])).join(',') + '}';
  }
  const DIRECT = () => css.beans.PropertyState.DIRECT_VALUE;
  const isDirect = s => { const d = DIRECT(); return s === d || (!!s && !!d && s.value !== undefined && s.value === d.value); };
  /* the properties of `names` set directly on obj (not from a style), wrapped, as [name, any] */
  const ALWAYS = new Set(['CellStyle', 'ParaStyleName']);
  function directProps(obj, names) {
    let have = names;
    try {
      const info = obj.getPropertySetInfo();
      have = names.filter(n => info.hasPropertyByName(n));
    } catch (e) { /* no info: try them all */ }
    if (!have.length) return [];
    let states = null;
    try { states = obj.getPropertyStates(have); } catch (e) { states = null; }
    const out = [];
    have.forEach((n, i) => {
      if (states && !isDirect(states[i]) && !ALWAYS.has(n)) return;
      try { out.push([n, obj.$precise.getPropertyValue(n)]); } catch (e) { /* not readable here */ }
    });
    return out;
  }
  function propsSig(obj, names) { return directProps(obj, names).map(([n, v]) => n + '=' + sigOf(v)).join(';'); }
  function setProps(obj, pairs) {
    for (const [n, v] of pairs) { try { obj.setPropertyValue(n, v); } catch (e) { /* read only, or not here */ } }
  }
  /* obj gets exactly `pairs` of `names` as direct formatting: the rest back to the style's */
  function sameProps(obj, names, pairs) {
    const have = new Set(pairs.map(p => p[0]));
    for (const n of names) {
      if (have.has(n)) continue;
      try { obj.setPropertyToDefault(n); } catch (e) { /* not here */ }
    }
    setProps(obj, pairs);
  }

  const kindOf = doc => {
    try {
      if (doc.supportsService('com.sun.star.sheet.SpreadsheetDocument')) return 'sheet';
      if (doc.supportsService('com.sun.star.text.TextDocument')) return 'text';
      if (doc.supportsService('com.sun.star.presentation.PresentationDocument')) return 'slides';
      if (doc.supportsService('com.sun.star.drawing.DrawingDocument')) return 'draw';
    } catch (e) { /* none of those */ }
    return 'other';
  };

  /* ================= spreadsheets ================= */
  const CELL = ['CellStyle', 'CellBackColor', 'IsCellBackgroundTransparent', 'CharColor', 'CharWeight', 'CharPosture',
    'CharUnderline', 'CharStrikeout', 'CharHeight', 'CharFontName', 'CharFontFamily', 'NumberFormat', 'HoriJustify',
    'VertJustify', 'IsTextWrapped', 'RotateAngle', 'TopBorder', 'BottomBorder', 'LeftBorder', 'RightBorder',
    'ParaIndent', 'ShrinkToFit', 'CellProtection'];
  // formatting signatures as small numbers, the same across the documents of a session
  const fmtIds = new Map();
  const fmtId = s => { let i = fmtIds.get(s); if (i === undefined) { i = fmtIds.size; fmtIds.set(s, i); } return i; };
  const SEP = '\u0001', CSEP = '\u0002';

  function sheetModel(doc) {
    const sheets = doc.getSheets(), n = sheets.getCount(), out = [];
    for (let i = 0; i < n; i++) {
      const sh = sheets.getByIndex(i), name = sh.getName();
      const cur = sh.createCursor();
      cur.gotoEndOfUsedArea(false);
      const a = cur.getRangeAddress(), rows = a.EndRow + 1, cols = a.EndColumn + 1;
      const range = sh.getCellRangeByPosition(0, 0, cols - 1, rows - 1);
      const f = range.getFormulaArray();
      const fmt = [];
      for (let y = 0; y < rows; y++) fmt.push(new Array(cols).fill(-1));
      const uniq = range.getUniqueCellFormatRanges(), un = uniq.getCount();
      for (let u = 0; u < un; u++) {
        const r = uniq.getByIndex(u), id = fmtId(propsSig(r, CELL));
        for (const ad of r.getRangeAddresses()) {
          for (let y = ad.StartRow; y <= Math.min(ad.EndRow, rows - 1); y++) for (let x = ad.StartColumn; x <= Math.min(ad.EndColumn, cols - 1); x++) fmt[y][x] = id;
        }
      }
      // what an untouched cell of this sheet reads as: trailing ones do not count
      let blank = '' + SEP + '-1';
      try { blank = '' + SEP + fmtId(propsSig(sh.getCellByPosition(cols, rows), CELL)); } catch (e) { /* the sheet's last column or row */ }
      const cells = f.map((r, y) => r.map((v, x) => v + SEP + fmt[y][x]));
      const widths = [];
      const colsApi = sh.getColumns();
      for (let x = 0; x < cols; x++) { try { widths.push(colsApi.getByIndex(x).getPropertyValue('Width')); } catch (e) { widths.push(0); } }
      out.push({ name, cells, blank, widths, cols });
    }
    return { kind: 'sheet', sheets: out };
  }
  const rowKey = (row, blank) => { let e = row.length; while (e > 0 && row[e - 1] === blank) e--; return row.slice(0, e).join(CSEP); };
  const cellAt = (m, y, x) => (m.cells[y] && m.cells[y][x] !== undefined ? m.cells[y][x] : m.blank);

  /* their cell (ty, x) into mine (my, x): the formula, and the formatting exactly */
  function copyCell(tsh, msh, ty, my, x) {
    const tc = tsh.getCellByPosition(x, ty), mc = msh.getCellByPosition(x, my);
    const tf = tc.getFormula();
    if (mc.getFormula() !== tf) mc.setFormula(tf);
    sameProps(mc, CELL, directProps(tc, CELL));
  }
  function copyRowHeight(tsh, msh, ty, my) {
    try {
      const tr = tsh.getRows().getByIndex(ty), mr = msh.getRows().getByIndex(my);
      setProps(mr, directProps(tr, ['Height', 'OptimalHeight', 'IsVisible']));
    } catch (e) { /* keep it */ }
  }

  function mergeSheet(msh, tsh, b, m, t, stats) {
    const W = Math.max(b.cols, m.cols, t.cols);
    const keys = x => x.cells.map(r => rowKey(r, x.blank));
    const ops = plan3(keys(b), keys(m), keys(t));
    for (const op of ops.reverse()) {
      const nm = op.m1 - op.m0, nt = op.t1 - op.t0, nb = op.b1 - op.b0;
      if (!op.both) {
        if (nt > nm) msh.getRows().insertByIndex(op.m0 + nm, nt - nm);
        else if (nm > nt) msh.getRows().removeByIndex(op.m0 + nt, nm - nt);
        for (let j = 0; j < nt; j++) {
          const ty = op.t0 + j, my = op.m0 + j;
          for (let x = 0; x < W; x++) {
            if (j < nm && cellAt(m, op.m0 + j, x) === cellAt(t, ty, x)) continue;
            if (j >= nm && cellAt(t, ty, x) === t.blank) continue;
            copyCell(tsh, msh, ty, my, x);
            stats.cells++;
          }
          copyRowHeight(tsh, msh, ty, my);
        }
        stats.rows += Math.max(nm, nt);
      } else if (nm === nt && nb === nt) {
        // rows both changed: by cell, theirs where only they changed it
        for (let j = 0; j < nt; j++) {
          for (let x = 0; x < W; x++) {
            const bc = cellAt(b, op.b0 + j, x), mc = cellAt(m, op.m0 + j, x), tc = cellAt(t, op.t0 + j, x);
            if (tc !== bc && mc === bc) { copyCell(tsh, msh, op.t0 + j, op.m0 + j, x); stats.cells++; }
            else if (tc !== bc && mc !== bc && tc !== mc) stats.clashes++;
          }
        }
      } else stats.clashes++;
    }
    // column widths theirs changed
    const colsApi = msh.getColumns();
    for (let x = 0; x < Math.min(t.widths.length, b.widths.length, m.widths.length); x++) {
      if (t.widths[x] !== b.widths[x] && m.widths[x] === b.widths[x]) {
        try { colsApi.getByIndex(x).setPropertyValue('Width', t.widths[x]); } catch (e) { /* keep it */ }
      }
    }
  }

  function mergeSheets(mine, theirs, B, M, T, stats) {
    const sheets = mine.getSheets();
    const names = x => x.sheets.map(s => s.name);
    const ops = plan3(names(B), names(M), names(T));
    // pairs of mine's and theirs' sheets to merge by cell: each name both have, in the base too
    // (sheets added or removed by them are added or removed here; renamed ones renamed)
    for (const op of ops.slice().reverse()) {
      const nm = op.m1 - op.m0, nt = op.t1 - op.t0;
      if (op.both) { stats.clashes++; continue; }
      if (nm === nt) {
        for (let j = 0; j < nt; j++) {
          const was = M.sheets[op.m0 + j].name, now = T.sheets[op.t0 + j].name;
          try { sheets.getByName(was).setName(now); M.sheets[op.m0 + j].name = now; stats.sheets++; } catch (e) { stats.clashes++; }
        }
        continue;
      }
      for (let j = op.m1 - 1; j >= op.m0; j--) {
        const n = M.sheets[j].name;
        if (T.sheets.some(s => s.name === n)) continue;
        try { sheets.removeByName(n); M.sheets.splice(j, 1); stats.sheets++; } catch (e) { stats.clashes++; }
      }
      let at = op.m0;
      for (let j = op.t0; j < op.t1; j++) {
        const n = T.sheets[j].name;
        if (M.sheets.some(s => s.name === n)) { at++; continue; }
        try {
          sheets.importSheet(theirs, n, at);
          M.sheets.splice(at, 0, T.sheets[j]);
          at++;
          stats.sheets++;
        } catch (e) { stats.clashes++; }
      }
    }
    const tSheets = theirs.getSheets();
    for (const ts of T.sheets) {
      const bs = B.sheets.find(s => s.name === ts.name), ms = M.sheets.find(s => s.name === ts.name);
      if (!bs || !ms || ms === ts) continue;
      mergeSheet(sheets.getByName(ts.name), tSheets.getByName(ts.name), bs, ms, ts, stats);
    }
  }

  /* ================= text documents ================= */
  const PARA = ['ParaStyleName', 'ParaAdjust', 'ParaLastLineAdjust', 'ParaLeftMargin', 'ParaRightMargin', 'ParaFirstLineIndent',
    'ParaTopMargin', 'ParaBottomMargin', 'ParaLineSpacing', 'ParaBackColor', 'ParaTabStops', 'NumberingStyleName',
    'NumberingLevel', 'NumberingIsNumber', 'ParaIsNumberingRestart', 'NumberingStartValue', 'OutlineLevel', 'PageDescName',
    'PageNumberOffset', 'BreakType', 'ParaKeepTogether', 'ParaSplit', 'ParaOrphans', 'ParaWidows', 'ParaContextMargin',
    'ParaTopBorder', 'ParaBottomBorder', 'ParaLeftBorder', 'ParaRightBorder', 'WritingMode'];
  const CHAR = ['CharStyleName', 'CharFontName', 'CharFontStyleName', 'CharFontFamily', 'CharFontPitch', 'CharHeight', 'CharWeight',
    'CharPosture', 'CharUnderline', 'CharUnderlineColor', 'CharUnderlineHasColor', 'CharStrikeout', 'CharColor', 'CharBackColor',
    'CharBackTransparent', 'CharHighlight', 'CharCaseMap', 'CharEscapement', 'CharEscapementHeight', 'CharShadowed',
    'CharContoured', 'CharRelief', 'CharKerning', 'CharAutoKerning', 'CharWordMode', 'CharHidden', 'CharOverline',
    'CharLocale', 'CharFontNameAsian', 'CharHeightAsian', 'CharWeightAsian', 'CharPostureAsian', 'CharFontNameComplex',
    'CharHeightComplex', 'CharWeightComplex', 'CharPostureComplex', 'HyperLinkURL', 'HyperLinkTarget', 'HyperLinkName',
    'CharRotation', 'CharScaleWidth'];

  function textModel(doc) {
    const blocks = [];
    for (const el of doc.getText().createEnumeration()) {
      if (el.supportsService('com.sun.star.text.TextTable')) {
        let cells = '';
        try {
          for (const n of el.getCellNames()) cells += n + '=' + el.getCellByName(n).getString() + CSEP;
        } catch (e) { cells = '?'; }
        blocks.push({ obj: el, table: true, simple: false, key: 'T' + SEP + el.getRows().getCount() + 'x' + el.getColumns().getCount() + SEP + cells });
        continue;
      }
      let key = 'P' + SEP + propsSig(el, PARA), simple = true;
      const portions = [];
      for (const p of el.createEnumeration()) {
        let type = 'Text';
        try { type = p.getPropertyValue('TextPortionType'); } catch (e) { /* text */ }
        const text = p.getString();
        if (type !== 'Text' && type !== 'SoftPageBreak') simple = false;
        const props = type === 'Text' ? directProps(p, CHAR) : [];
        if (type === 'Text') portions.push({ text, props });
        key += SEP + type + ':' + text + '|' + props.map(([n, v]) => n + '=' + sigOf(v)).join(';');
      }
      blocks.push({ obj: el, table: false, simple, portions, key });
    }
    return { kind: 'text', blocks };
  }

  const PARAGRAPH_BREAK = () => css.text.ControlCharacter.PARAGRAPH_BREAK;
  function paragraphBefore(doc, obj) {
    let prev = null;
    for (const el of doc.getText().createEnumeration()) {
      if (zetajs.sameUnoObject(el, obj)) return prev;
      prev = el;
    }
    return null;
  }
  /* a new empty paragraph right before block `before`; or at the end, after holder.obj (the last
     paragraph). Writer splits a paragraph by making a new one in front of it with the text before
     the split: split at its start, `before` keeps its identity; split at the end of the last one,
     its text moves to the new one in front, so holder.obj follows it there, and the one left at
     the end (the old object) is the empty one */
  function emptyAt(doc, before, holder) {
    const text = doc.getText();
    if (before) {
      if (before.table) { text.insertTextContentBefore(doc.createInstance('com.sun.star.text.Paragraph'), before.obj); return paragraphBefore(doc, before.obj); }
      text.insertControlCharacter(text.createTextCursorByRange(before.obj.getStart()), PARAGRAPH_BREAK(), false);
      return paragraphBefore(doc, before.obj);
    }
    if (holder.table) {
      text.insertTextContentAfter(doc.createInstance('com.sun.star.text.Paragraph'), holder.obj);
      let prev = null;
      for (const el of text.createEnumeration()) { if (prev && zetajs.sameUnoObject(prev, holder.obj)) return el; prev = el; }
      return null;
    }
    text.insertControlCharacter(text.createTextCursorByRange(holder.obj.getEnd()), PARAGRAPH_BREAK(), false);
    const front = paragraphBefore(doc, holder.obj), empty = holder.obj;
    holder.obj = front;
    return empty;
  }
  /* their block `tb` into mine, as a paragraph made of its portions; null where that cannot be */
  function putParagraph(doc, para, tb) {
    const text = doc.getText();
    for (const p of tb.portions) {
      if (!p.text) continue;
      // with its formatting; what LibreOffice refuses here (a style not in this document) left out
      const props = p.props.filter(([n, v]) => !(n === 'CharStyleName' && !sigOf(v)));
      try { text.insertTextPortion(p.text, props.map(([n, v]) => pv(n, v)), para.getEnd()); } catch (e) {
        try { text.insertTextPortion(p.text, props.filter(([n]) => n !== 'CharStyleName').map(([n, v]) => pv(n, v)), para.getEnd()); } catch (e2) {
          text.insertTextPortion(p.text, [], para.getEnd());
        }
      }
    }
    sameProps(para, PARA, directProps(tb.obj, PARA));
    return true;
  }
  function paragraphAt(doc, cursor) {
    try {
      const en = cursor.createEnumeration();
      for (const p of en) return p;
    } catch (e) { /* no paragraph there */ }
    return null;
  }
  /* a table made again from its rows, columns and cells' text, in front of `para` (where copying
     it cannot be done) */
  function tableByHand(mineDoc, para, tb) {
    const t = tb.obj;
    const nt = mineDoc.createInstance('com.sun.star.text.TextTable');
    nt.initialize(t.getRows().getCount(), t.getColumns().getCount());
    mineDoc.getText().insertTextContent(mineDoc.getText().createTextCursorByRange(para.getStart()), nt, false);
    for (const n of t.getCellNames()) { try { nt.getCellByName(n).setString(t.getCellByName(n).getString()); } catch (e) { /* not in the plain grid */ } }
  }
  /* any block, through LibreOffice's own copy and paste (tables, frames, fields, notes). A table:
     its cells from the first to the last selected (the table object itself gives nothing to copy) */
  function pasteBlock(mineDoc, theirsDoc, para, tb) {
    const tc = theirsDoc.getCurrentController(), mc = mineDoc.getCurrentController();
    if (!tc || !mc) return false;
    try {
      if (tb.table) { const n = tb.obj.getCellNames(); tc.select(tb.obj.getCellRangeByName(n[0] + ':' + n[n.length - 1])); }
      else { const r = theirsDoc.getText().createTextCursorByRange(tb.obj.getStart()); r.gotoEndOfParagraph(true); tc.select(r); }
      const tr = tc.getTransferable();
      if (!tr.getTransferDataFlavors().length) throw new Error('nothing to copy');
      const place = mineDoc.getText().createTextCursorByRange(para.getStart());
      mc.select(place);
      mc.insertTransferable(tr);
      // a table goes in front of the empty paragraph it was pasted into (that one stays: the
      // caller fills it with the next block or removes it)
      if (!tb.table) { const p = paragraphAt(mineDoc, mc.getViewCursor()); if (p) sameProps(p, PARA, directProps(tb.obj, PARA)); }
      return true;
    } catch (e) {
      console.warn('office: paste', e);
      if (tb.table) { try { tableByHand(mineDoc, para, tb); return true; } catch (e2) { console.warn('office: table', e2); } }
      return false;
    }
  }
  function removeBlock(doc, b) {
    try { b.obj.dispose(); return; } catch (e) { /* the last paragraph: emptied instead */ }
    try { b.obj.setString(''); } catch (e) { /* keep it */ }
  }

  function mergeText(mine, theirs, B, M, T, stats) {
    const k = x => x.blocks.map(b => b.key);
    const ops = plan3(k(B), k(M), k(T));
    stats.ops = ops.map(o => ({ ...o }));
    stats.keys = { B: k(B), M: k(M), T: k(T) };
    let pasted = false;
    for (const op of ops.reverse()) {
      if (op.both) { stats.clashes++; continue; }
      const at = op.m1 < M.blocks.length ? M.blocks[op.m1] : null;
      let holder = at ? null : M.blocks[M.blocks.length - 1];
      // the empty paragraph left behind a table pasted in front of it: the next block goes there
      let spare = null;
      for (let j = op.t0; j < op.t1; j++) {
        const tb = T.blocks[j];
        const para = spare || emptyAt(mine, at, holder);
        spare = null;
        if (!para) { stats.clashes++; continue; }
        if (!at) holder = { obj: para };
        if (!(tb.simple && !tb.table && putParagraph(mine, para, tb))) {
          if (!pasteBlock(mine, theirs, para, tb)) stats.clashes++;
          else if (tb.table) spare = para;
          pasted = true;
        }
        stats.blocks++;
      }
      if (spare) removeBlock(mine, { obj: spare });
      for (let i = op.m1 - 1; i >= op.m0; i--) { removeBlock(mine, M.blocks[i]); stats.blocks++; }
    }
    return pasted;
  }

  /* ================= presentations and drawings ================= */
  const SHAPE = ['FillColor', 'FillStyle', 'LineColor', 'LineStyle', 'LineWidth', 'Transformation', 'RotateAngle', 'ZOrder', 'Name'];
  function pagesOf(doc) { return doc.getDrawPages(); }
  function shapeKey(s) {
    let key = s.getShapeType() + SEP;
    try { const p = s.getPosition(), z = s.getSize(); key += p.X + ',' + p.Y + ',' + z.Width + ',' + z.Height; } catch (e) { /* no geometry */ }
    try { key += SEP + s.getString(); } catch (e) { /* no text */ }
    key += SEP + propsSig(s, SHAPE);
    return key;
  }
  function slideModel(doc) {
    const pages = pagesOf(doc), n = pages.getCount(), slides = [];
    for (let i = 0; i < n; i++) {
      const pg = pages.getByIndex(i), shapes = [];
      for (let j = 0; j < pg.getCount(); j++) { const s = pg.getByIndex(j); shapes.push({ obj: s, key: shapeKey(s) }); }
      let name = '';
      try { name = pg.getName(); } catch (e) { /* none */ }
      slides.push({ obj: pg, shapes, key: 'S' + SEP + name + SEP + shapes.map(s => s.key).join(CSEP) });
    }
    return { kind: 'slides', slides };
  }
  /* their shape into mine: geometry, text (with its formatting) and the common properties */
  function updateShape(ms, ts) {
    try { const p = ts.getPosition(); ms.setPosition(p); ms.setSize(ts.getSize()); } catch (e) { /* none */ }
    try {
      if (ms.getString() !== ts.getString()) {
        try { ms.copyText(ts); } catch (e) { ms.setString(ts.getString()); }
      }
    } catch (e) { /* no text */ }
    setProps(ms, directProps(ts, SHAPE.filter(n => n !== 'ZOrder')));
  }
  function addShape(mineDoc, mpg, ts) {
    try {
      const s = mineDoc.createInstance(ts.getShapeType());
      mpg.add(s);
      updateShape(s, ts);
      for (const n of ['Graphic', 'CustomShapeGeometry', 'PolyPolygon', 'Text']) {
        try { if (ts.getPropertySetInfo().hasPropertyByName(n)) s.setPropertyValue(n, ts.$precise.getPropertyValue(n)); } catch (e) { /* not that kind */ }
      }
      return true;
    } catch (e) {
      console.warn('office: shape', e);
      return false;
    }
  }
  function mergeShapes(mineDoc, mpg, tpg, b, m, t, stats) {
    const ops = plan3(b.shapes.map(s => s.key), m.shapes.map(s => s.key), t.shapes.map(s => s.key));
    for (const op of ops.reverse()) {
      if (op.both) { stats.clashes++; continue; }
      const nm = op.m1 - op.m0, nt = op.t1 - op.t0;
      for (let j = 0; j < Math.min(nm, nt); j++) {
        const ms = m.shapes[op.m0 + j].obj, ts = t.shapes[op.t0 + j].obj;
        if (ms.getShapeType() === ts.getShapeType()) updateShape(ms, ts);
        else { mpg.remove(ms); if (!addShape(mineDoc, mpg, ts)) stats.clashes++; }
        stats.shapes++;
      }
      for (let j = nt; j < nm; j++) { mpg.remove(m.shapes[op.m0 + j].obj); stats.shapes++; }
      for (let j = nm; j < nt; j++) { if (!addShape(mineDoc, mpg, t.shapes[op.t0 + j].obj)) stats.clashes++; stats.shapes++; }
    }
  }
  function mergeSlides(mine, theirs, B, M, T, stats) {
    const ops = plan3(B.slides.map(s => s.key), M.slides.map(s => s.key), T.slides.map(s => s.key));
    const pages = pagesOf(mine);
    for (const op of ops.reverse()) {
      const nm = op.m1 - op.m0, nt = op.t1 - op.t0, nb = op.b1 - op.b0;
      if (op.both && !(nm === nt && nb === nt)) { stats.clashes++; continue; }
      for (let j = 0; j < Math.min(nm, nt); j++) {
        const ms = M.slides[op.m0 + j], ts = T.slides[op.t0 + j];
        const bs = op.both ? B.slides[op.b0 + j] : ms;
        mergeShapes(mine, ms.obj, ts.obj, bs, ms, ts, stats);
        try { if (ms.obj.getName() !== ts.obj.getName()) ms.obj.setName(ts.obj.getName()); } catch (e) { /* unnamed */ }
        stats.slides++;
      }
      for (let j = nm - 1; j >= nt; j--) { pages.remove(M.slides[op.m0 + j].obj); stats.slides++; }
      for (let j = nm; j < nt; j++) {
        // insertNewByIndex(i) puts the new slide after slide i
        if (op.m0 + j === 0) { stats.clashes++; continue; }
        const pg = pages.insertNewByIndex(op.m0 + j - 1);
        const ts = T.slides[op.t0 + j];
        for (const s of ts.shapes) if (!addShape(mine, pg, s.obj)) stats.clashes++;
        try { pg.setName(ts.obj.getName()); } catch (e) { /* unnamed */ }
        stats.slides++;
      }
    }
  }

  /* ================= macros: the document's Basic and VBA modules ================= */
  // "library/module" → its code; null where the engine has no Basic (ZetaOffice) or it cannot be read
  function macroModel(doc) {
    let libs = null;
    try { libs = doc.BasicLibraries; } catch (e) { return null; }
    if (!libs) return null;
    const out = {};
    try {
      for (const ln of libs.getElementNames()) {
        try { if (!libs.isLibraryLoaded(ln)) libs.loadLibrary(ln); } catch (e) { /* as it is */ }
        const lib = libs.getByName(ln);
        for (const mn of lib.getElementNames()) out[ln + '/' + mn] = String(lib.getByName(mn));
      }
    } catch (e) { return null; }
    return out;
  }
  // a module only they changed (added, removed): theirs; both changed it: mine kept (a clash)
  function mergeMacros(mine, theirs, B, M, T, stats) {
    if (!B || !M || !T) return;
    const libs = mine.BasicLibraries;
    let vba = false;
    try { vba = !!libs.VBACompatibilityMode; } catch (e) { vba = false; }
    for (const key of new Set([...Object.keys(B), ...Object.keys(M), ...Object.keys(T)])) {
      const b = B[key], m = M[key], t = T[key];
      if (t === b || t === m) continue;
      if (m !== b) { stats.clashes++; continue; }
      const i = key.indexOf('/'), ln = key.slice(0, i), mn = key.slice(i + 1);
      try {
        if (!libs.hasByName(ln)) libs.createLibrary(ln);
        const lib = libs.getByName(ln);
        if (t === undefined) {
          if (lib.hasByName(mn)) lib.removeByName(mn);
          if (vba) { try { lib.removeModuleInfo(mn); } catch (e) { /* none */ } }
        } else if (lib.hasByName(mn)) lib.replaceByName(mn, t);
        else {
          // a VBA project's module has its kind before its code (without it, the file cannot be
          // saved as Excel or Word with macros): theirs, normal or class; a document's own module
          // (ThisWorkbook, a sheet's) comes with its sheet, not by hand
          if (vba) {
            let type = css.script.ModuleType.NORMAL;
            try { type = theirs.BasicLibraries.getByName(ln).getModuleInfo(mn).ModuleType; } catch (e) { /* normal */ }
            if (type === css.script.ModuleType.DOCUMENT) { stats.clashes++; continue; }
            if (!lib.hasModuleInfo(mn)) lib.insertModuleInfo(mn, new css.script.ModuleInfo({ ModuleType: type }));
          }
          lib.insertByName(mn, t);
        }
        stats.macros++;
      } catch (e) { console.warn('office: macro', key, e); stats.clashes++; }
    }
  }

  /* ================= the whole thing ================= */
  function model(doc) {
    const k = kindOf(doc);
    let m = { kind: k };
    if (k === 'sheet') m = sheetModel(doc);
    else if (k === 'text') m = textModel(doc);
    else if (k === 'slides' || k === 'draw') m = slideModel(doc);
    m.macros = macroModel(doc);
    // Round 32: its comments (office_comments.js), merged on their own
    try { m.comments = typeof OC !== 'undefined' ? OC.model(doc, k) : null; } catch (e) { m.comments = null; }
    return m;
  }
  /* theirs (a document loaded hidden) into mine (the one open here): base, the model when the two
     last agreed. Returns the stats: what came in, and the clashes (both changed: mine kept) */
  /* mine's model with what is compared (the keys, a sheet's cells) as mine's file reads back, the
     objects the merge changes from the document itself; where the two do not line up, the
     document's own (Round 29) */
  function aligned(M, R) {
    if (!R || R.kind !== M.kind) return M;
    if (M.kind === 'sheet' && R.sheets.length === M.sheets.length) {
      M.sheets.forEach((sh, i) => {
        const r = R.sheets[i];
        if (r.name === sh.name && r.cells.length === sh.cells.length && r.cols === sh.cols) { sh.cells = r.cells; sh.blank = r.blank; sh.widths = r.widths; }
      });
    } else if (M.kind === 'text' && R.blocks.length === M.blocks.length) {
      M.blocks.forEach((b, i) => { if (R.blocks[i].table === b.table) b.key = R.blocks[i].key; });
    } else if ((M.kind === 'slides' || M.kind === 'draw') && R.slides.length === M.slides.length) {
      M.slides.forEach((sl, i) => {
        const r = R.slides[i];
        if (r.shapes.length !== sl.shapes.length) return;
        sl.key = r.key;
        sl.shapes.forEach((sh, j) => { sh.key = r.shapes[j].key; });
      });
    }
    if (R.macros) M.macros = R.macros;
    if (R.comments) M.comments = R.comments;
    return M;
  }
  /* mineRead, when given: mine's model as its file reads back (Round 29: base and theirs are read
     from files, so mine is too, else what a format does not keep exactly looks like a change here) */
  function merge(mine, theirs, base, mineRead, asUser) {
    const stats = { cells: 0, rows: 0, sheets: 0, blocks: 0, slides: 0, shapes: 0, macros: 0, comments: 0, clashes: 0, pasted: false };
    const M = aligned(model(mine), mineRead), T = model(theirs);
    if (!base || base.kind !== M.kind || T.kind !== M.kind) throw new Error('nothing to merge with');
    const um = mine.getUndoManager ? mine.getUndoManager() : null;
    if (um) um.enterUndoContext('changes from elsewhere');
    // the view as it is: put back after (pasting moves it)
    const ctrl = mine.getCurrentController();
    let view = null, keep = null;
    try { view = ctrl.getViewData(); } catch (e) { view = null; }
    try {
      if (M.kind === 'text') {
        const vc = ctrl.getViewCursor();
        keep = [mine.getText().createTextCursorByRange(vc.getStart()), mine.getText().createTextCursorByRange(vc.getEnd())];
      }
    } catch (e) { keep = null; }
    try {
      if (M.kind === 'sheet') mergeSheets(mine, theirs, base, M, T, stats);
      else if (M.kind === 'text') stats.pasted = mergeText(mine, theirs, base, M, T, stats);
      else if (M.kind === 'slides' || M.kind === 'draw') mergeSlides(mine, theirs, base, M, T, stats);
      mergeMacros(mine, theirs, base.macros, M.macros, T.macros, stats);
      if (typeof OC !== 'undefined') OC.merge(mine, M.kind, base.comments, M.comments, T.comments, stats, asUser || ((n, f) => f()));
    } finally {
      if (um) um.leaveUndoContext();
      if (keep) {
        try { const vc = ctrl.getViewCursor(); vc.gotoRange(keep[0], false); vc.gotoRange(keep[1], true); } catch (e) { /* it went away */ }
      }
      if (view && stats.pasted) { try { ctrl.restoreViewData(view); } catch (e) { /* as it is */ } }
    }
    return { stats, model: T };
  }

  return { init, model, merge, kindOf, plan3, diffHunks, sigOf };
})();
