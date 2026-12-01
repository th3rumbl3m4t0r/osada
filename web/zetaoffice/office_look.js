/* osada's look of a file while LibreOffice opens under it (Round 36). The office's page shows at
   once what LibreOffice will show a moment later, drawn as LibreOffice draws it: a spreadsheet as
   Calc's grid (its headers, cells, cursor, scroll bars and sheet tabs, from the file itself, an ODS:
   osada reads it in the browser), a text as Writer's pages (the PDF LibreOffice made of it, the
   ready-made view, src/osada1/renditions.rs). Then LibreOffice, put where the look was (sheet, first
   row and column, the cell; the page and how far down), takes its place without a jump.
   Sizes and colours as LibreOffice in WebAssembly draws them (measured: tests/office36.py, probes).

   OfficeLook.sheet(host, odsBytes) and OfficeLook.pages(host, pdfBytes, {zoom}) give a look (or
   null: nothing to show): look.state(), look.hide(), look.destroy(). */
'use strict';
(() => {
/* ---- Calc's measures (LibreOffice 25 in WebAssembly, 100 %) ---- */
const PPTX = 0.064757, PPTY = 0.067135;   // pixels per twip, across and down (Calc's own, not 1/15)
const HEAD_H = 25, ROWHEAD_W = 44, BAR = 14, BOTTOM = 40, TABS = 26;
const UI_FONT = '"Noto Sans", "DejaVu Sans", sans-serif';
const TWIPS = { in: 1440, cm: 1440 / 2.54, mm: 144 / 2.54, pt: 20, pc: 240, px: 15 };
const tw = len => { const m = /^(-?[\d.]+)(in|cm|mm|pt|pc|px)?$/.exec(String(len || '').trim()); return m ? Math.round(+m[1] * TWIPS[m[2] || 'cm']) : 0; };
const pxX = t => Math.floor(t * PPTX);
const pxY = t => Math.floor(t * PPTY);
const DEF_COL = 1280, DEF_ROW = 256;         // 2.258 cm, 0.452 cm
const MAXC = 1024, MAXR = 1048576;

/* the page's colours (osada's theme, which LibreOffice takes too: office.js lookXcu) */
function palette() {
  const st = getComputedStyle(document.documentElement);
  const day = document.documentElement.classList.contains('theme-day');
  const v = (n, d) => (st.getPropertyValue('--' + n).trim() || d);
  const hex = c => { const m = /^#([0-9a-f]{6})$/i.exec(c); return m ? [0, 2, 4].map(i => parseInt(m[1].slice(i, i + 2), 16)) : [0, 0, 0]; };
  const css = a => '#' + a.map(x => Math.max(0, Math.min(255, Math.round(x))).toString(16).padStart(2, '0')).join('');
  const panel = v('panel', day ? '#dbe0e6' : '#201810'), bg = v('bg', day ? '#ccd2da' : '#17110c');
  const accent = v('accent', '#3b8a3e');
  const P = {
    day, panel, bg, fg: v('fg', day ? '#1f262e' : '#ddd2c4'), border: v('border', day ? '#a6afbb' : '#4a3c2d'), accent,
    base: day ? v('panel-2', '#e9edf1') : bg,
    head: css(hex(panel).map(x => x + (day ? -20 : 20))),
    accentDark: css(hex(accent).map(x => Math.floor(x * 0.877))),
    grid: '#cccccc', shade: day ? '#ffffff' : '#000000',
    // Qt's scroll bars (Fusion), as LibreOffice draws them in each theme
    sb: day ? { edge: '#b0b3b7', sep: '#b8bbbe', line: '#f7f9fa', from: '#fafbfc', to: '#eff2f4', trough: '#e2e5e7', arrow: '#6f747a', tip: '#b4b7bb', thumbLine: '#f7f9fa', after: '#b0b4b8' }
      : { edge: '#1e1711', sep: '#1f1912', line: '#4c443c', from: '#352c23', to: '#322a21', trough: '#302820', arrow: '#9e9488', tip: '#6a6055', thumbLine: '#4c443c', after: '#1e1811' },
  };
  return P;
}

/* ---- a zip's parts (an ODS, a DOCX) ---- */
async function unzip(bytes, want) {
  const u8 = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
  const dv = new DataView(u8.buffer, u8.byteOffset, u8.byteLength);
  let e = u8.length - 22;
  while (e >= 0 && dv.getUint32(e, true) !== 0x06054b50) e--;
  if (e < 0) throw new Error('not a zip');
  const n = dv.getUint16(e + 10, true);
  let p = dv.getUint32(e + 16, true);
  const out = {};
  const dec = new TextDecoder();
  for (let i = 0; i < n && p + 46 <= u8.length; i++) {
    if (dv.getUint32(p, true) !== 0x02014b50) break;
    const method = dv.getUint16(p + 10, true), csize = dv.getUint32(p + 20, true);
    const nl = dv.getUint16(p + 28, true), xl = dv.getUint16(p + 30, true), cl = dv.getUint16(p + 32, true), off = dv.getUint32(p + 42, true);
    const name = dec.decode(u8.subarray(p + 46, p + 46 + nl));
    p += 46 + nl + xl + cl;
    if (!want.includes(name)) continue;
    const at = off + 30 + dv.getUint16(off + 26, true) + dv.getUint16(off + 28, true);
    const data = u8.subarray(at, at + csize);
    if (method === 0) out[name] = data;
    else if (method === 8) out[name] = new Uint8Array(await new Response(new Blob([data]).stream().pipeThrough(new DecompressionStream('deflate-raw'))).arrayBuffer());
  }
  return out;
}
const xmlOf = b => (b ? new DOMParser().parseFromString(new TextDecoder().decode(b), 'application/xml') : null);

/* ---- an ODS, as much of it as the look draws ---- */
const NS = {
  office: 'urn:oasis:names:tc:opendocument:xmlns:office:1.0', style: 'urn:oasis:names:tc:opendocument:xmlns:style:1.0',
  text: 'urn:oasis:names:tc:opendocument:xmlns:text:1.0', table: 'urn:oasis:names:tc:opendocument:xmlns:table:1.0',
  fo: 'urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0', svg: 'urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0',
  config: 'urn:oasis:names:tc:opendocument:xmlns:config:1.0', calcext: 'urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0',
};
const at = (el, ns, n) => (el && el.hasAttributeNS(NS[ns], n) ? el.getAttributeNS(NS[ns], n) : null);
const kids = (el, ns, n) => (el ? Array.from(el.children).filter(k => k.namespaceURI === NS[ns] && (!n || k.localName === n)) : []);
const kid = (el, ns, n) => kids(el, ns, n)[0] || null;

function cellProps(st, fonts) {
  const o = {};
  const t = kid(st, 'style', 'text-properties'), c = kid(st, 'style', 'table-cell-properties'), p = kid(st, 'style', 'paragraph-properties');
  if (t) {
    const fn = at(t, 'style', 'font-name');
    if (fn) o.font = fonts.get(fn) || fn;
    const ff = at(t, 'fo', 'font-family');
    if (ff) o.font = ff.replace(/^['"]|['"]$/g, '');
    const fs = at(t, 'fo', 'font-size');
    if (fs && /pt$/.test(fs)) o.size = parseFloat(fs);
    const fw = at(t, 'fo', 'font-weight');
    if (fw) o.bold = fw === 'bold' || +fw >= 600;
    const fi = at(t, 'fo', 'font-style');
    if (fi) o.italic = fi === 'italic' || fi === 'oblique';
    const co = at(t, 'fo', 'color');
    if (co && /^#[0-9a-f]{6}$/i.test(co)) o.color = co;
    if (at(t, 'style', 'use-window-font-color') === 'true') o.color = null;
    const ul = at(t, 'style', 'text-underline-style');
    if (ul) o.under = ul !== 'none';
    const lt = at(t, 'style', 'text-line-through-style');
    if (lt) o.strike = lt !== 'none';
  }
  if (c) {
    const bg = at(c, 'fo', 'background-color');
    if (bg) o.bg = /^#[0-9a-f]{6}$/i.test(bg) ? bg : null;
    const va = at(c, 'style', 'vertical-align');
    if (va) o.va = va === 'automatic' ? null : va;
    const wr = at(c, 'fo', 'wrap-option');
    if (wr) o.wrap = wr === 'wrap';
    const src = at(c, 'style', 'text-align-source');
    if (src) o.fix = src === 'fix';
    for (const [k, sides] of [['border', ['t', 'b', 'l', 'r']], ['border-top', ['t']], ['border-bottom', ['b']], ['border-left', ['l']], ['border-right', ['r']]]) {
      const v = at(c, 'fo', k);
      if (v === null) continue;
      const m = /([\d.]+)(pt|cm|mm|in|px)\s+(\w+)\s+(#[0-9a-f]{6})/i.exec(v);
      const b = !m || v === 'none' || m[3] === 'none' ? null : { w: Math.max(1, Math.round(tw(m[1] + m[2]) / 15)), c: m[4], double: m[3] === 'double' };
      for (const s of sides) o['b' + s] = b;
    }
  }
  if (p) {
    const ta = at(p, 'fo', 'text-align');
    if (ta) o.ha = { left: 'start', right: 'end', start: 'start', end: 'end', center: 'center', justify: 'start' }[ta] || null;
    const ml = at(p, 'fo', 'margin-left');
    if (ml) o.indent = Math.round(tw(ml) * PPTX);
  }
  return o;
}

async function readOds(bytes) {
  const f = await unzip(bytes, ['content.xml', 'styles.xml', 'settings.xml']);
  const cx = xmlOf(f['content.xml']), sx = xmlOf(f['styles.xml']), gx = xmlOf(f['settings.xml']);
  if (!cx) throw new Error('no content');
  const fonts = new Map();
  for (const d of [sx, cx]) for (const ff of d ? d.getElementsByTagNameNS(NS.style, 'font-face') : []) {
    const fam = at(ff, 'svg', 'font-family');
    if (fam) fonts.set(at(ff, 'style', 'name'), fam.replace(/^['"]|['"]$/g, ''));
  }
  // cell styles: named (styles.xml) with their parents, automatic (content.xml)
  const named = new Map(), auto = new Map(), colW = new Map(), rowH = new Map(), tableShown = new Map();
  let def = { font: 'Liberation Sans', size: 10 };
  const scan = (box, into) => {
    for (const el of box ? box.children : []) {
      if (el.localName === 'default-style' && at(el, 'style', 'family') === 'table-cell') def = Object.assign(def, cellProps(el, fonts));
      if (el.localName !== 'style') continue;
      const fam = at(el, 'style', 'family'), name = at(el, 'style', 'name');
      if (fam === 'table-cell') into.set(name, el);
      else if (fam === 'table-column') { const p = kid(el, 'style', 'table-column-properties'); const w = p && at(p, 'style', 'column-width'); if (w) colW.set(name, tw(w)); }
      else if (fam === 'table-row') { const p = kid(el, 'style', 'table-row-properties'); const h = p && at(p, 'style', 'row-height'); if (h) rowH.set(name, tw(h)); }
      else if (fam === 'table') { const p = kid(el, 'style', 'table-properties'); tableShown.set(name, !(p && at(p, 'table', 'display') === 'false')); }
    }
  };
  if (sx) { scan(kid(sx.documentElement, 'office', 'styles'), named); scan(kid(sx.documentElement, 'office', 'automatic-styles'), named); }
  scan(kid(cx.documentElement, 'office', 'automatic-styles'), auto);
  const resolved = new Map();
  const styleOf = name => {
    if (resolved.has(name || '')) return resolved.get(name || '');
    const chain = [];
    let el = auto.get(name) || named.get(name);
    for (let g = 0; el && g < 20; g++) {
      chain.unshift(el);
      const parent = at(el, 'style', 'parent-style-name');
      el = parent ? named.get(parent) : null;
    }
    if (!chain.length && named.get('Default')) chain.push(named.get('Default'));
    const s = Object.assign({}, def);
    for (const c of chain) Object.assign(s, cellProps(c, fonts));
    resolved.set(name || '', s);
    return s;
  };
  // the sheets
  const body = kid(kid(cx.documentElement, 'office', 'body'), 'office', 'spreadsheet');
  const sheets = [];
  for (const t of kids(body, 'table', 'table')) {
    const sh = { name: at(t, 'table', 'name') || 'Sheet' + (sheets.length + 1), shown: tableShown.get(at(t, 'table', 'style-name')) !== false,
      cols: [], colStyle: [], rows: [], rowStyle: [], cells: new Map(), merged: new Map(), covered: new Set() };
    let c = 0;
    const colEls = [];
    const gather = el => { for (const k of el.children) { if (k.namespaceURI !== NS.table) continue; if (k.localName === 'table-column') colEls.push(k); else if (/^table-(column-group|header-columns|columns)$/.test(k.localName)) gather(k); } };
    gather(t);
    for (const k of colEls) {
      const n = Math.min(+(at(k, 'table', 'number-columns-repeated') || 1), MAXC - c);
      const w = colW.get(at(k, 'table', 'style-name')) || DEF_COL, hidden = /collapse|filter/.test(at(k, 'table', 'visibility') || '');
      const ds = at(k, 'table', 'default-cell-style-name');
      for (let i = 0; i < n; i++, c++) { sh.cols[c] = hidden ? 0 : w; sh.colStyle[c] = ds; }
      if (c >= MAXC) break;
    }
    let r = 0;
    const rowEls = [];
    const gatherR = el => { for (const k of el.children) { if (k.namespaceURI !== NS.table) continue; if (k.localName === 'table-row') rowEls.push(k); else if (/^table-(row-group|header-rows|rows)$/.test(k.localName)) gatherR(k); } };
    gatherR(t);
    for (const k of rowEls) {
      const rep = +(at(k, 'table', 'number-rows-repeated') || 1);
      const h = rowH.get(at(k, 'table', 'style-name')) || DEF_ROW, hidden = /collapse|filter/.test(at(k, 'table', 'visibility') || '');
      const ds = at(k, 'table', 'default-cell-style-name');
      // the cells of one row (a run of repeated rows: the same cells in each)
      const cells = [];
      let cc = 0;
      for (const el of k.children) {
        if (el.namespaceURI !== NS.table || (el.localName !== 'table-cell' && el.localName !== 'covered-table-cell')) continue;
        const n = Math.min(+(at(el, 'table', 'number-columns-repeated') || 1), MAXC - cc);
        const covered = el.localName === 'covered-table-cell';
        const vt = at(el, 'office', 'value-type'), err = at(el, 'calcext', 'value-type') === 'error';
        let text = null, note = false;
        const lines = [];
        for (const p of el.children) {
          if (p.namespaceURI === NS.office && p.localName === 'annotation') { note = true; continue; }
          if (p.namespaceURI === NS.text && (p.localName === 'p' || p.localName === 'h')) lines.push(inlineText(p));
        }
        if (lines.length) text = lines.join('\n');
        const cs = +(at(el, 'table', 'number-columns-spanned') || 1), rs = +(at(el, 'table', 'number-rows-spanned') || 1);
        const style = at(el, 'table', 'style-name');
        if (text !== null || style || covered || note || cs > 1 || rs > 1) cells.push({ c: cc, n, text, vt: err ? 'error' : vt, style, covered, note, cs, rs });
        cc += n;
        if (cc >= MAXC) break;
      }
      const n = Math.min(rep, MAXR - r);
      // a long run of empty rows (the rest of the sheet) is not kept one by one
      for (let i = 0; i < n && r < 20000; i++, r++) {
        sh.rows[r] = hidden ? 0 : h;
        sh.rowStyle[r] = ds;
        for (const x of cells) for (let j = 0; j < x.n; j++) {
          const key = r * MAXC + x.c + j;
          if (x.covered) { sh.covered.add(key); continue; }
          if (x.text !== null || x.style || x.note) sh.cells.set(key, { text: x.text, vt: x.vt, s: styleOf(x.style || sh.colStyle[x.c + j] || ds), note: x.note });
          if (x.cs > 1 || x.rs > 1) sh.merged.set(key, { cs: x.cs, rs: x.rs });
        }
      }
      if (r >= 20000 && n > 0) { sh.restRow = h; break; }
      if (n < rep) break;
    }
    sh.styleOf = styleOf;
    sheets.push(sh);
  }
  // where Calc had it (settings.xml): the sheet, each sheet's cursor and first row and column
  const view = { active: null, grid: true, headers: true, tabs: true, zoom: 100 };
  if (gx) {
    const items = el => { const o = {}; for (const it of kids(el, 'config', 'config-item')) o[at(it, 'config', 'name')] = it.textContent; return o; };
    for (const m of gx.getElementsByTagNameNS(NS.config, 'config-item-map-indexed')) {
      if (at(m, 'config', 'name') !== 'Views') continue;
      const e = kid(m, 'config', 'config-item-map-entry');
      if (!e) break;
      const g = items(e);
      view.active = g.ActiveTable || null;
      if (g.ShowGrid) view.grid = g.ShowGrid !== 'false';
      if (g.HasColumnRowHeaders) view.headers = g.HasColumnRowHeaders !== 'false';
      if (g.HasSheetTabs) view.tabs = g.HasSheetTabs !== 'false';
      if (g.ZoomValue) view.zoom = +g.ZoomValue || 100;
      const tables = kids(e, 'config', 'config-item-map-named').find(x => at(x, 'config', 'name') === 'Tables');
      for (const te of kids(tables, 'config', 'config-item-map-entry')) {
        const sh = sheets.find(s => s.name === at(te, 'config', 'name'));
        if (!sh) continue;
        const v = items(te);
        sh.cur = { r: +v.CursorPositionY || 0, c: +v.CursorPositionX || 0 };
        // no split: the bottom left pane is the one shown
        sh.first = { r: +(v.PositionBottom || 0), c: +(v.PositionLeft || 0) };
        if (v.HorizontalSplitMode === '2' || v.VerticalSplitMode === '2') sh.freeze = { c: v.HorizontalSplitMode === '2' ? +v.HorizontalSplitPosition || 0 : 0, r: v.VerticalSplitMode === '2' ? +v.VerticalSplitPosition || 0 : 0 };
        if (v.ZoomValue) sh.zoom = +v.ZoomValue || 100;
        if (v.ShowGrid) sh.grid = v.ShowGrid !== 'false';
      }
    }
  }
  return { sheets, view };
}
function inlineText(el) {
  let s = '';
  for (const n of el.childNodes) {
    if (n.nodeType === 3) s += n.nodeValue;
    else if (n.nodeType === 1) {
      if (n.namespaceURI === NS.text && n.localName === 's') s += ' '.repeat(+(at(n, 'text', 'c') || 1));
      else if (n.namespaceURI === NS.text && n.localName === 'tab') s += '\t';
      else if (n.namespaceURI === NS.text && n.localName === 'line-break') s += '\n';
      else if (n.namespaceURI === NS.office && n.localName === 'annotation') continue;
      else s += inlineText(n);
    }
  }
  return s;
}

/* ---- the canvas the look is drawn on, the stage's size, sharp on every screen ---- */
function surface(host) {
  const cv = document.createElement('canvas');
  cv.className = 'office-look';
  cv.setAttribute('aria-hidden', 'true');
  host.appendChild(cv);
  const fit = () => {
    const d = window.devicePixelRatio || 1;
    const ref = document.getElementById('qtcanvas'), rr = ref && ref.getBoundingClientRect();
    const w = Math.max(1, rr && rr.width ? Math.floor(rr.width) : host.clientWidth), h = Math.max(1, rr && rr.height ? Math.floor(rr.height) : host.clientHeight);
    cv.style.width = w + 'px'; cv.style.height = h + 'px';
    cv.width = Math.round(w * d); cv.height = Math.round(h * d);
    const g = cv.getContext('2d');
    g.setTransform(d, 0, 0, d, 0, 0);
    return { g, w, h };
  };
  return { cv, fit };
}
const FONT_FILES = {
  'Liberation Sans': ['LiberationSans-Regular', 'LiberationSans-Bold', 'LiberationSans-Italic', 'LiberationSans-BoldItalic'],
  'Liberation Serif': ['LiberationSerif-Regular', 'LiberationSerif-Bold', 'LiberationSerif-Italic', 'LiberationSerif-BoldItalic'],
  'Liberation Mono': ['LiberationMono-Regular', 'LiberationMono-Bold', 'LiberationMono-Italic', 'LiberationMono-BoldItalic'],
  'Liberation Sans Narrow': ['LiberationSansNarrow-Regular', 'LiberationSansNarrow-Bold', 'LiberationSansNarrow-Italic', 'LiberationSansNarrow-BoldItalic'],
  'Carlito': ['Carlito-Regular', 'Carlito-Bold', 'Carlito-Italic', 'Carlito-BoldItalic'],
  'Caladea': ['Caladea-Regular', 'Caladea-Bold', 'Caladea-Italic', 'Caladea-BoldItalic'],
  'Noto Sans': ['NotoSans-Regular', 'NotoSans-Bold', 'NotoSans-Italic', 'NotoSans-BoldItalic'],
  'Noto Serif': ['NotoSerif-Regular', 'NotoSerif-Bold', 'NotoSerif-Italic', 'NotoSerif-BoldItalic'],
  'DejaVu Sans': ['DejaVuSans', 'DejaVuSans-Bold', 'DejaVuSans-Oblique', 'DejaVuSans-BoldOblique'],
};
const FONT_ALIASES = { 'Arial': 'Liberation Sans', 'Helvetica': 'Liberation Sans', 'Times New Roman': 'Liberation Serif', 'Times': 'Liberation Serif', 'Courier New': 'Liberation Mono', 'Calibri': 'Carlito', 'Cambria': 'Caladea', 'Arial Narrow': 'Liberation Sans Narrow' };
let fontsAdded = false;
function addFonts() {
  if (fontsAdded || typeof FontFace !== 'function') return;
  fontsAdded = true;
  const styles = [['400', 'normal'], ['700', 'normal'], ['400', 'italic'], ['700', 'italic']];
  const add = (family, files) => files.forEach((f, i) => { try { document.fonts.add(new FontFace(family, `url(soffice.data/instdir/share/fonts/truetype/${f}.ttf) format('truetype')`, { weight: styles[i][0], style: styles[i][1] })); } catch (e) { /* not this one */ } });
  for (const [fam, files] of Object.entries(FONT_FILES)) add(fam, files);
  for (const [alias, fam] of Object.entries(FONT_ALIASES)) add(alias, FONT_FILES[fam]);
}
// the stage's size changed: drawn again (once a frame)
function watchSize(host, draw) {
  if (typeof ResizeObserver !== 'function') return null;
  let last = '', due = false;
  const o = new ResizeObserver(() => {
    const k = host.clientWidth + 'x' + host.clientHeight;
    if (k === last || due) return;
    last = k; due = true;
    requestAnimationFrame(() => { due = false; draw(); });
  });
  o.observe(host);
  return o;
}
const fontsReady = (list, ms) => Promise.race([Promise.all(list.map(f => document.fonts.load(f).catch(() => null))), new Promise(r => setTimeout(r, ms))]);

/* Qt's scroll bar (Fusion) as LibreOffice draws it: arrows at both ends, the thumb */
function scrollBar(g, P, x, y, len, vertical, at, size) {
  const S = P.sb, W = BAR;
  const rect = (a, b, w, h, c) => { g.fillStyle = c; if (vertical) g.fillRect(x + b, y + a, h, w); else g.fillRect(x + a, y + b, w, h); };
  // across the bar: the body's shading
  const across = (a, w) => { for (let k = 0; k < W; k++) { const t = k / (W - 1); rect(a, k, w, 1, mix(S.from, S.to, t)); } };
  rect(0, 0, len, 1, S.edge);
  across(0, len);
  const box = a => { rect(a, 1, 13, 1, S.line); rect(a, W - 1, 13, 1, S.line); rect(a, 1, 1, W - 1, S.line); rect(a + 12, 1, 1, W - 1, S.line); };
  box(0); box(len - 13);
  rect(13, 0, 1, W, S.sep); rect(len - 14, 0, 1, W, S.sep);
  // the arrows
  const tri = (cA, dir) => {
    for (let i = 0; i < 4; i++) {
      const a = cA + (dir < 0 ? i : -i), from = 7 - i, n = 1 + 2 * i;
      g.fillStyle = i ? S.arrow : S.tip;
      if (vertical) g.fillRect(x + from, y + a, n, 1); else g.fillRect(x + a, y + from, 1, n);
    }
  };
  tri(4, -1); tri(len - 6, 1);
  // the trough, the thumb
  const t0 = 14, tl = len - 28;
  rect(t0, 1, tl, W - 1, S.trough);
  const th = Math.max(20, Math.round(tl * Math.min(1, size))), ta = t0 + Math.round((tl - th) * Math.max(0, Math.min(1, at)));
  across(ta, th);
  rect(ta, 1, th, 1, S.thumbLine); rect(ta, 1, 1, W - 1, S.thumbLine); rect(ta + th - 1, 1, 1, W - 1, S.thumbLine);
  if (ta > t0) rect(ta - 1, 0, 1, W, S.after);
  if (ta + th < t0 + tl) rect(ta + th, 0, 1, W, S.after);
}
function mix(a, b, t) {
  const p = c => [1, 3, 5].map(i => parseInt(c.slice(i, i + 2), 16));
  const x = p(a), y = p(b);
  return '#' + x.map((v, i) => Math.round(v + (y[i] - v) * t).toString(16).padStart(2, '0')).join('');
}
const colName = c => { let s = ''; for (let n = c + 1; n > 0; n = Math.floor((n - 1) / 26)) s = String.fromCharCode(65 + ((n - 1) % 26)) + s; return s; };

/* ================= a spreadsheet: Calc's grid ================= */
class SheetLook {
  constructor(host, book, opts) {
    this.host = host;
    this.book = book;
    // LibreOffice will have it editable (the person may change it): Calc's bar of tabs as then
    this.editable = !!(opts && opts.editable);
    this.kind = 'sheet';
    const shown = book.sheets.filter(s => s.shown);
    this.tabs = shown.length ? shown : book.sheets;
    this.sh = this.tabs.find(s => s.name === book.view.active) || this.tabs[0];
    for (const s of this.tabs) { s.first = s.first || { r: 0, c: 0 }; s.cur = s.cur || { r: 0, c: 0 }; }
    this.s = surface(host);
    this.P = palette();
    this.touched = false;
    this.onResize = () => this.draw();
    window.addEventListener('resize', this.onResize);
    this.ro = watchSize(host, () => this.draw());
    this.s.cv.addEventListener('wheel', e => { e.preventDefault(); this.wheel(e); }, { passive: false });
    this.s.cv.addEventListener('mousedown', e => this.click(e));
  }
  async ready() {
    addFonts();
    const used = new Set();
    for (const x of this.sh.cells.values()) if (x.s && x.text) used.add(this.font(x.s));
    await fontsReady([...used].slice(0, 12).concat(['16px "Noto Sans"', 'bold 13px "Noto Sans"', '13px "Noto Sans"', '13.33px "Liberation Sans"', 'bold 13.33px "Liberation Sans"']), 800);
    this.draw();
    document.fonts.ready.then(() => { if (this.s.cv.isConnected) this.draw(); });
  }
  colW(c) { const t = this.sh.cols[c]; return pxX(t === undefined ? DEF_COL : t); }
  rowH(r) { const t = this.sh.rows[r]; return pxY(t === undefined ? (this.sh.restRow || DEF_ROW) : t); }
  cell(r, c) { return this.sh.cells.get(r * MAXC + c); }
  draw() {
    const { g, w: W, h: H } = this.s.fit();
    const P = this.P, sh = this.sh;
    this.W = W; this.H = H;
    const right = W - BAR, bottom = H - BOTTOM;
    g.fillStyle = '#ffffff';
    g.fillRect(ROWHEAD_W, HEAD_H, right - ROWHEAD_W, bottom - HEAD_H);
    // the columns and rows in sight
    const cols = [], rows = [];
    for (let c = sh.first.c, x = ROWHEAD_W; x < right && c < MAXC; c++) { const w = this.colW(c); if (w) cols.push({ c, x, w }); x += w; }
    for (let r = sh.first.r, y = HEAD_H; y < bottom && r < MAXR; r++) { const h = this.rowH(r); if (h) rows.push({ r, y, h }); y += h; }
    this.cols = cols; this.rows = rows;
    const colAt = new Map(cols.map(k => [k.c, k])), rowAt = new Map(rows.map(k => [k.r, k]));
    g.save();
    g.beginPath(); g.rect(ROWHEAD_W, HEAD_H, right - ROWHEAD_W, bottom - HEAD_H); g.clip();
    // the grid
    if (this.book.view.grid && sh.grid !== false) {
      g.fillStyle = P.grid;
      for (const k of cols) g.fillRect(k.x + k.w - 1, HEAD_H, 1, bottom - HEAD_H);
      for (const k of rows) g.fillRect(ROWHEAD_W, k.y + k.h - 1, right - ROWHEAD_W, 1);
    }
    // backgrounds (the column's and the row's own too), then merged cells over their grid
    for (const rk of rows) for (const ck of cols) {
      const key = rk.r * MAXC + ck.c;
      if (sh.covered.has(key)) continue;
      const x = this.cell(rk.r, ck.c);
      const s = x ? x.s : (sh.colStyle[ck.c] || sh.rowStyle[rk.r]) ? sh.styleOf(sh.colStyle[ck.c] || sh.rowStyle[rk.r]) : null;
      const m = sh.merged.get(key);
      const ext = m ? this.extent(rk, ck, m) : { w: ck.w, h: rk.h };
      if (s && s.bg) { g.fillStyle = s.bg; g.fillRect(ck.x, rk.y - 1, ext.w + 1, ext.h); }
      else if (m) { g.fillStyle = '#ffffff'; g.fillRect(ck.x, rk.y, ext.w - 1, ext.h - 1); }
    }
    // borders
    for (const rk of rows) for (const ck of cols) {
      const x = this.cell(rk.r, ck.c);
      if (!x || !x.s) continue;
      const s = x.s, m = sh.merged.get(rk.r * MAXC + ck.c), e = m ? this.extent(rk, ck, m) : { w: ck.w, h: rk.h };
      const line = (b, X, Y, w, h) => { if (!b) return; g.fillStyle = b.c; g.fillRect(X, Y, w, h); };
      if (s.bt) line(s.bt, ck.x - 1, rk.y - 1, e.w + 1, s.bt.w);
      if (s.bb) line(s.bb, ck.x - 1, rk.y + e.h - 1, e.w + 1, s.bb.w);
      if (s.bl) line(s.bl, ck.x - 1, rk.y - 1, s.bl.w, e.h + 1);
      if (s.br) line(s.br, ck.x + e.w - 1, rk.y - 1, s.br.w, e.h + 1);
    }
    // the text
    for (const rk of rows) for (const ck of cols) {
      const x = this.cell(rk.r, ck.c);
      if (x && x.text) this.text(g, rk, ck, x, colAt);
      if (x && x.note) { g.fillStyle = '#ff0000'; g.fillRect(ck.x + ck.w - 5, rk.y, 4, 4); }
    }
    // the cell cursor, LibreOffice's accent
    const cur = sh.cur, ck = colAt.get(cur.c), rk = rowAt.get(cur.r);
    if (ck && rk) {
      const m = sh.merged.get(cur.r * MAXC + cur.c), e = m ? this.extent(rk, ck, m) : { w: ck.w, h: rk.h };
      const x0 = ck.x, y0 = rk.y, x1 = ck.x + e.w - 1, y1 = rk.y + e.h - 1;
      g.fillStyle = P.accent;
      g.fillRect(x0 - 2, y0 - 2, x1 - x0 + 4, 2); g.fillRect(x0 - 2, y1, x1 - x0 + 4, 2);
      g.fillRect(x0 - 2, y0 - 2, 2, y1 - y0 + 4); g.fillRect(x1, y0 - 2, 2, y1 - y0 + 4);
      g.fillRect(x1 - 2, y1 - 2, 5, 5);
    }
    g.restore();
    this.headers(g, cols, rows, right, bottom);
    // the scroll bars, the sheet tabs
    const lastR = Math.max(sh.rows.length, sh.first.r + rows.length * 2), lastC = Math.max(sh.cols.length > 1000 ? 0 : sh.cols.length, sh.first.c + cols.length * 2);
    g.fillStyle = P.border; g.fillRect(right, 0, BAR, 5);
    g.fillStyle = P.shade; g.fillRect(right + 3, 2, 8, 1);
    scrollBar(g, P, right, 5, bottom - 5, true, sh.first.r / Math.max(1, lastR - rows.length), rows.length / Math.max(rows.length * 2 + 2, lastR));
    scrollBar(g, P, 0, bottom, right, false, sh.first.c / Math.max(1, lastC - cols.length), cols.length / Math.max(cols.length * 2 + 2, lastC));
    g.fillStyle = P.panel; g.fillRect(right, bottom, BAR, BOTTOM);
    this.tabBar(g, H - TABS, W);
  }
  extent(rk, ck, m) {
    let w = 0, h = 0;
    for (let c = ck.c; c < ck.c + m.cs; c++) w += this.colW(c);
    for (let r = rk.r; r < rk.r + m.rs; r++) h += this.rowH(r);
    return { w, h };
  }
  font(s) { return `${s.italic ? 'italic ' : ''}${s.bold ? 'bold ' : ''}${Math.round((s.size || 10) * 4 / 3 * 100) / 100}px "${s.font || 'Liberation Sans'}", "Liberation Sans", sans-serif`; }
  text(g, rk, ck, x, colAt) {
    const s = x.s, sh = this.sh;
    const m = sh.merged.get(rk.r * MAXC + ck.c), e = m ? this.extent(rk, ck, m) : { w: ck.w, h: rk.h };
    const num = /^(float|percentage|currency|date|time|boolean)$/.test(x.vt || '');
    const ha = s.ha && s.fix !== false ? s.ha : s.ha && s.fix === false ? (num ? 'end' : 'start') : (num ? 'end' : x.vt === 'boolean' ? 'center' : 'start');
    g.font = this.font(s);
    g.fillStyle = s.color || '#000000';
    const lines = String(x.text).split('\n');
    const size = (s.size || 10) * 4 / 3;
    const lineH = Math.round(size * 1.15);
    let clipX0 = ck.x, clipX1 = ck.x + e.w - 1;
    let text = lines[0];
    if (lines.length === 1 && !s.wrap) {
      const tw0 = g.measureText(text).width;
      if (tw0 > e.w - 3) {
        if (num) { const hw = g.measureText('#').width; text = '#'.repeat(Math.max(1, Math.floor((e.w - 3) / hw))); }
        else if (!m) {
          // the text runs on into the empty cells beside it (Calc's way), to the first one with something in it
          const free = c => { const o = sh.cells.get(rk.r * MAXC + c); return !(o && o.text) && !sh.covered.has(rk.r * MAXC + c) && !sh.merged.get(rk.r * MAXC + c); };
          if (ha !== 'end') for (let c = ck.c + 1, x1 = clipX1; c < MAXC && x1 - ck.x < tw0 + 4; c++) { if (!free(c)) break; x1 += this.colW(c); clipX1 = x1; }
          if (ha !== 'start') for (let c = ck.c - 1, x0 = clipX0; c >= 0 && ck.x + e.w - x0 < tw0 + 4; c--) { if (!free(c)) break; x0 -= this.colW(c); clipX0 = x0; }
        }
      }
    }
    // wrapped: the lines the width gives
    let out = lines;
    if (s.wrap) {
      out = [];
      for (const l of lines) {
        let cur = '';
        for (const word of l.split(/(\s+)/)) {
          const t = cur + word;
          if (cur && g.measureText(t).width > e.w - 4) { out.push(cur.trimEnd()); cur = word.trimStart(); } else cur = t;
        }
        out.push(cur);
      }
    } else out = [text].concat(lines.slice(1));
    const blockH = lineH * (out.length - 1);
    const va = s.va || 'bottom';
    let base = va === 'top' ? rk.y + Math.round(size) : va === 'middle' ? rk.y + Math.round((e.h - 1 - blockH) / 2 + size * 0.35) : rk.y + e.h - 4 - blockH;
    g.save();
    g.beginPath(); g.rect(clipX0, rk.y, clipX1 - clipX0, e.h - 1); g.clip();
    for (const l of out) {
      const w0 = g.measureText(l).width, ind = s.indent || 0;
      const tx = ha === 'end' ? ck.x + e.w - 2 - w0 : ha === 'center' ? ck.x + Math.round((e.w - 1 - w0) / 2) : ck.x + 1 + ind;
      g.fillText(l, Math.round(tx), base);
      if (s.under || s.strike) {
        const yy = s.under ? base + 2 : base - Math.round(size * 0.3);
        g.fillRect(Math.round(tx), yy, Math.ceil(w0), 1);
      }
      base += lineH;
    }
    g.restore();
  }
  headers(g, cols, rows, right, bottom) {
    const P = this.P, cur = this.sh.cur;
    // the corner, the column letters, the row numbers
    g.fillStyle = P.panel; g.fillRect(0, 0, ROWHEAD_W, HEAD_H);
    g.fillStyle = P.border;
    g.fillRect(ROWHEAD_W - 1, 0, 1, HEAD_H - 1); g.fillRect(0, HEAD_H - 1, ROWHEAD_W - 1, 1);
    g.fillRect(ROWHEAD_W, HEAD_H - 1, right - ROWHEAD_W, 1);
    g.fillRect(ROWHEAD_W - 1, 0, right - ROWHEAD_W + 1, 1);
    g.save();
    g.beginPath(); g.rect(ROWHEAD_W, 0, right - ROWHEAD_W, HEAD_H - 1); g.clip();
    g.font = `16px ${UI_FONT}`;
    g.textBaseline = 'alphabetic';
    for (const k of cols) {
      const on = k.c === cur.c;
      g.fillStyle = on ? P.accent : P.head; g.fillRect(k.x, 1, k.w - 1, HEAD_H - 2);
      g.fillStyle = on ? P.accentDark : P.border; g.fillRect(k.x + k.w - 1, on ? 0 : 1, 1, HEAD_H - (on ? 1 : 2));
      const t = colName(k.c), tw0 = g.measureText(t).width;
      g.fillStyle = on ? '#ffffff' : P.fg;
      g.fillText(t, Math.round(k.x + (k.w - 1 - tw0) / 2), 18);
    }
    g.restore();
    g.save();
    g.beginPath(); g.rect(0, HEAD_H, ROWHEAD_W, bottom - HEAD_H); g.clip();
    g.font = `16px ${UI_FONT}`;
    for (const k of rows) {
      const on = k.r === cur.r;
      g.fillStyle = P.border; g.fillRect(0, k.y, 1, k.h); g.fillRect(ROWHEAD_W - 1, k.y, 1, k.h);
      g.fillStyle = on ? P.accent : P.head; g.fillRect(1, k.y, ROWHEAD_W - 2, k.h - 1);
      g.fillStyle = on ? P.accentDark : P.border; g.fillRect(0, k.y + k.h - 1, ROWHEAD_W - 1, 1);
      const t = String(k.r + 1), tw0 = g.measureText(t).width;
      g.fillStyle = on ? '#ffffff' : P.fg;
      g.fillText(t, Math.round(1 + (ROWHEAD_W - 2 - tw0) / 2), k.y + Math.round((k.h - 1) / 2) + 7);
    }
    g.restore();
  }
  tabBar(g, y, W) {
    const P = this.P;
    g.fillStyle = P.panel; g.fillRect(0, y, W, TABS);
    // an editable sheet's bar: the list of sheets first, "+" after the buttons, the tabs further on
    const o = this.editable ? 26 : 0;
    if (this.editable) {
      g.fillStyle = '#3a3a38';
      for (const r of [9, 12, 15]) g.fillRect(14, y + r, 10, 1);
      g.fillStyle = P.fg;
      g.fillRect(146, y + 11, 17, 3); g.fillRect(153, y + 4, 3, 17);
    }
    g.save();
    g.translate(o, 0);
    // the four buttons: first, back, on, last
    const tri = (tipX, baseX) => {
      const dir = Math.sign(baseX - tipX);
      for (let d = 0; d <= 7; d++) {
        const half = 7 - d, from = Math.min(baseX, baseX - dir * half), to = Math.max(baseX, baseX - dir * half);
        g.fillStyle = P.border;
        g.fillRect(from, y + 12 - d, to - from + 1, 1);
        if (d) g.fillRect(from, y + 12 + d, to - from + 1, 1);
        // a pointing-on triangle's lower edge has the shade beside it
        if (dir < 0 && d) { g.fillStyle = P.shade; g.fillRect(to + 1, y + 12 + d, 2, 1); }
      }
    };
    g.fillStyle = P.shade;
    g.fillRect(15, y + 5, 1, 16); g.fillRect(101, y + 5, 1, 16); g.fillRect(23, y + 6, 1, 15); g.fillRect(48, y + 5, 1, 16);
    g.fillStyle = P.border; g.fillRect(14, y + 4, 1, 16); g.fillRect(100, y + 4, 1, 16);
    tri(15, 22); tri(40, 47); tri(73, 66); tri(98, 91);
    g.restore();
    // the tabs
    let x = this.editable ? 174 : 116;
    for (const s of this.tabs) {
      const on = s === this.sh;
      g.font = `${on ? 'bold ' : ''}13px ${UI_FONT}`;
      const tw0 = g.measureText(s.name).width, w = Math.round(tw0 + 26.5);
      if (on) { g.fillStyle = P.base; g.fillRect(x, y, w, TABS); g.fillStyle = P.fg; g.fillRect(x, y + TABS - 3, w, 3); }
      else { g.fillStyle = P.border; g.fillRect(x + w - 1, y + 5, 1, 15); }
      g.fillStyle = P.fg;
      g.fillText(s.name, Math.round(x + (w - tw0) / 2), y + 17);
      s.tabX = [x, x + w];
      x += w;
    }
  }
  wheel(e) {
    const sh = this.sh;
    const n = Math.max(1, Math.round(Math.abs(e.deltaY) / 33));
    if (e.shiftKey || Math.abs(e.deltaX) > Math.abs(e.deltaY)) sh.first.c = Math.max(0, sh.first.c + Math.sign(e.deltaX || e.deltaY) * n);
    else sh.first.r = Math.max(0, sh.first.r + Math.sign(e.deltaY) * n);
    this.touched = true;
    this.draw();
  }
  click(e) {
    const r = this.s.cv.getBoundingClientRect(), x = e.clientX - r.left, y = e.clientY - r.top;
    if (y >= this.H - TABS) {
      const t = this.tabs.find(s => s.tabX && x >= s.tabX[0] && x < s.tabX[1]);
      if (t && t !== this.sh) { this.sh = t; this.touched = true; this.draw(); }
      return;
    }
    const ck = (this.cols || []).find(k => x >= k.x && x < k.x + k.w), rk = (this.rows || []).find(k => y >= k.y && y < k.y + k.h);
    if (ck && rk) { this.sh.cur = { r: rk.r, c: ck.c }; this.touched = true; this.draw(); }
  }
  /* where it is, for LibreOffice to be put there */
  state() { const sh = this.sh; return { kind: 'sheet', sheet: sh.name, first: Object.assign({}, sh.first), cur: Object.assign({}, sh.cur), touched: this.touched }; }
  hide() { this.s.cv.classList.add('gone'); }
  destroy() { window.removeEventListener('resize', this.onResize); if (this.ro) this.ro.disconnect(); this.s.cv.remove(); }
}

/* ================= a text: Writer's pages ================= */
const BORDER_TW = 284;          // Writer's space above the first page and between pages
let pdfjsLib = null;
async function pdfjs() {
  if (!pdfjsLib) {
    pdfjsLib = await import('/static/pdf.min.mjs');
    pdfjsLib.GlobalWorkerOptions.workerSrc = '/static/pdf.worker.min.mjs';
  }
  return pdfjsLib;
}
class PagesLook {
  constructor(host, pdf, zoom) {
    this.host = host;
    this.pdf = pdf;
    this.kind = 'text';
    this.zoom = zoom || 100;
    this.top = 0;
    this.touched = false;
    this.s = surface(host);
    this.P = palette();
    this.pages = [];
    this.images = new Map();
    this.onResize = () => this.draw();
    window.addEventListener('resize', this.onResize);
    this.ro = watchSize(host, () => this.draw());
    this.s.cv.addEventListener('wheel', e => { e.preventDefault(); this.top = Math.max(0, Math.min(this.maxTop || 0, this.top + e.deltaY)); this.touched = true; this.draw(); }, { passive: false });
  }
  async ready() {
    const n = this.pdf.numPages;
    let y = BORDER_TW;
    for (let i = 1; i <= n; i++) {
      const p = await this.pdf.getPage(i);
      const vp = p.getViewport({ scale: 1 });
      const wt = Math.round(vp.width * 20), ht = Math.round(vp.height * 20);
      this.pages.push({ p, wt, ht, yt: y });
      y += ht + BORDER_TW;
    }
    this.docTw = y;
    await this.draw(true);
  }
  scale() { return this.zoom / 100; }
  async draw(wait) {
    const { g, w: W, h: H } = this.s.fit();
    const P = this.P, z = this.scale();
    const viewW = W - BAR;
    g.fillStyle = P.bg; g.fillRect(0, 0, viewW, H);
    this.maxTop = Math.max(0, Math.round(this.docTw * z / 15) - H);
    const S = '#686766';
    const pend = [];
    for (const pg of this.pages) {
      const pw = Math.round(pg.wt * z / 15), ph = Math.round(pg.ht * z / 15);
      const L = Math.max(BORDER_TW / 15, Math.floor((viewW - pw) / 2)), T = Math.round(pg.yt * z / 15) - this.top;
      if (T > H || T + ph < 0) continue;
      // the page's shadow and edge (Writer's)
      const band = (x, y, w, h, a) => { g.fillStyle = S; g.globalAlpha = a; g.fillRect(x, y, w, h); g.globalAlpha = 1; };
      [0.012, 0.086, 0.173].forEach((a, i) => band(L, T - 5 + i, pw, 1, a));
      [0.025, 0.111, 0.2, 0.296].forEach((a, i) => band(L - 6 + i, T, 1, ph, a));
      [0.26, 0.17, 0.086].forEach((a, i) => band(L + pw + 1 + i, T, 1, ph, a));
      [0.35, 0.26, 0.18, 0.086, 0.012].forEach((a, i) => band(L, T + ph + 3 + i, pw, 1, a));
      g.fillStyle = S;
      g.fillRect(L - 2, T - 2, pw + 3, 1); g.fillRect(L - 2, T - 2, 1, ph + 5); g.fillRect(L + pw, T - 2, 1, ph + 5); g.fillRect(L - 2, T + ph + 2, pw + 3, 1);
      g.fillStyle = '#ffffff'; g.fillRect(L, T, pw, ph);
      const key = pg.p.pageNumber + '@' + z;
      const img = this.images.get(key);
      if (img) g.drawImage(img, L, T, pw, ph);
      else pend.push(this.render(pg, z, pw, ph, key));
    }
    scrollBar(g, P, viewW, 0, H, true, this.maxTop ? this.top / this.maxTop : 0, H / Math.max(H, Math.round(this.docTw * z / 15)));
    if (pend.length) {
      const all = Promise.all(pend).then(() => this.draw());
      if (wait) await Promise.race([all, new Promise(r => setTimeout(r, 2500))]);
    }
  }
  async render(pg, z, pw, ph, key) {
    if (this.images.has(key) || (this.busy && this.busy.has(key))) return;
    (this.busy = this.busy || new Set()).add(key);
    const d = window.devicePixelRatio || 1;
    const vp = pg.p.getViewport({ scale: (pw * d) / (pg.wt / 20) });
    const c = document.createElement('canvas');
    c.width = Math.ceil(vp.width); c.height = Math.ceil(vp.height);
    try { await pg.p.render({ canvasContext: c.getContext('2d'), viewport: vp, background: '#ffffff' }).promise; this.images.set(key, c); } catch (e) { /* the white page then */ }
    this.busy.delete(key);
  }
  state() { return { kind: 'text', top: this.top, zoom: this.zoom, touched: this.touched }; }
  hide() { this.s.cv.classList.add('gone'); }
  destroy() { window.removeEventListener('resize', this.onResize); if (this.ro) this.ro.disconnect(); this.s.cv.remove(); try { this.pdf.destroy(); } catch (e) { /* gone */ } }
}

/* ================= a presentation or a drawing: Impress's and Draw's page ================= */
// the page at a whole zoom that fits (LibreOffice's zoom is a whole percent), in the middle; LibreOffice
// is then put at the same zoom and place (office_thread.js putAt), so both are where the look is
const PX_MM100 = 96 / 2540;
class SlideLook {
  constructor(host, pdf, kind, margins) {
    this.host = host;
    this.pdf = pdf;
    this.kind = kind;            // 'slides' (Impress) or 'draw' (Draw: its layers' tabs below)
    this.margins = margins;      // Draw's page margins (1/100 mm), drawn as it draws them
    this.page = 0;
    this.touched = false;
    this.s = surface(host);
    this.P = palette();
    this.images = new Map();
    this.onResize = () => this.draw();
    window.addEventListener('resize', this.onResize);
    this.ro = watchSize(host, () => this.draw());
    this.s.cv.addEventListener('wheel', e => {
      e.preventDefault();
      const n = Math.max(0, Math.min(this.pages.length - 1, this.page + Math.sign(e.deltaY)));
      if (n !== this.page) { this.page = n; this.touched = true; this.draw(); }
    }, { passive: false });
  }
  async ready() {
    this.pages = [];
    for (let i = 1; i <= this.pdf.numPages; i++) {
      const p = await this.pdf.getPage(i);
      const vp = p.getViewport({ scale: 1 });
      // points to 1/100 mm
      this.pages.push({ p, w: Math.round(vp.width * 2540 / 72), h: Math.round(vp.height * 2540 / 72) });
    }
    if (!this.pages.length) throw new Error('no pages');
    await this.draw(true);
  }
  geometry() {
    const W = this.W, H = this.H, pg = this.pages[this.page];
    const viewW = W - BAR, viewH = H - (this.kind === 'draw' ? BOTTOM : BAR);
    const zoom = Math.max(10, Math.floor(Math.min(viewW / (pg.w * 1.04), viewH / (pg.h * 1.04)) / PX_MM100 * 100));
    const k = PX_MM100 * zoom / 100;
    const visW = viewW / k, visH = viewH / k;
    const x = Math.round(-(visW - pg.w) / 2), y = Math.round(-(visH - pg.h) / 2);
    return { viewW, viewH, zoom, k, x, y, L: Math.round(-x * k), T: Math.round(-y * k), R: Math.round((pg.w - x) * k), B: Math.round((pg.h - y) * k), visW, visH };
  }
  async draw(wait) {
    const { g, w: W, h: H } = this.s.fit();
    this.W = W; this.H = H;
    const P = this.P, pg = this.pages[this.page], G = this.g = this.geometry();
    g.fillStyle = P.bg; g.fillRect(0, 0, G.viewW, G.viewH);
    const { L, T, R, B } = G;
    // the page's shadow, its edge (drawinglayer's)
    const S = '#8d8b8c';
    [[0.45, 1], [0.093, 2], [0.017, 3]].forEach(([a, d]) => {
      g.globalAlpha = a; g.fillStyle = S;
      g.fillRect(L - 1 - d, T - 1 - d, R - L + 3 + 2 * d, 1); g.fillRect(L - 1 - d, B + 1 + d, R - L + 3 + 2 * d, 1);
      g.fillRect(L - 1 - d, T - d, 1, B - T + 1 + 2 * d); g.fillRect(R + 1 + d, T - d, 1, B - T + 1 + 2 * d);
    });
    g.globalAlpha = 1;
    g.fillStyle = S; g.fillRect(L - 1, T - 1, R - L + 3, B - T + 3);
    g.fillStyle = '#949599'; g.fillRect(L, T, R - L + 1, B - T + 1);
    g.fillStyle = '#ffffff'; g.fillRect(L + 1, T + 1, R - L - 1, B - T - 1);
    const key = this.page + '@' + G.zoom + '@' + (window.devicePixelRatio || 1);
    const img = this.images.get(key);
    let pend = null;
    if (img) { g.save(); g.beginPath(); g.rect(L + 1, T + 1, R - L - 1, B - T - 1); g.clip(); g.drawImage(img, L, T, R - L, B - T); g.restore(); }
    else pend = this.render(pg, R - L, B - T, key);
    if (this.margins) {
      const m = this.margins, k = G.k;
      g.fillStyle = '#dcdcdc';
      const x0 = Math.round(L + m[0] * k), y0 = Math.round(T + m[1] * k), x1 = Math.round(R - m[2] * k), y1 = Math.round(B - m[3] * k);
      g.fillRect(x0, y0, x1 - x0, 1); g.fillRect(x0, y1, x1 - x0 + 1, 1); g.fillRect(x0, y0, 1, y1 - y0); g.fillRect(x1, y0, 1, y1 - y0);
    }
    // the scroll bars (a third of the work area across: the page with one of its widths on each side)
    if (this.kind === 'draw') {
      scrollBar(g, P, G.viewW, 0, G.viewH, true, 0.25, 0.03);
      scrollBar(g, P, 0, G.viewH, G.viewW, false, 0.5, G.visW / (3 * pg.w));
      g.fillStyle = P.panel; g.fillRect(G.viewW, G.viewH, BAR, H - G.viewH);
      this.layerTabs(g, H - TABS, W);
    } else {
      scrollBar(g, P, G.viewW, 0, G.viewH, true, 0.17, 0.03);
      scrollBar(g, P, 0, G.viewH, G.viewW, false, 0.5, G.visW / (3 * pg.w));
      g.fillStyle = P.panel; g.fillRect(G.viewW, G.viewH, BAR, BAR);
    }
    if (pend) {
      const done = pend.then(() => { if (this.s.cv.isConnected) this.draw(); });
      if (wait) await Promise.race([done, new Promise(r => setTimeout(r, 2500))]);
    }
  }
  // Draw's tabs of layers, as Calc's sheet tabs (one: "Layout")
  layerTabs(g, y, W) {
    const P = this.P;
    g.fillStyle = P.panel; g.fillRect(0, y, W, TABS);
    SheetLook.prototype.tabBar.call({ P, editable: false, sh: this.layer = this.layer || { name: 'Layout' }, tabs: [this.layer] }, g, y, W);
  }
  async render(pg, w, h, key) {
    if (this.images.has(key) || (this.busy && this.busy.has(key))) return;
    (this.busy = this.busy || new Set()).add(key);
    const d = window.devicePixelRatio || 1;
    const vp = pg.p.getViewport({ scale: (w * d) / pg.p.getViewport({ scale: 1 }).width });
    const c = document.createElement('canvas');
    c.width = Math.ceil(vp.width); c.height = Math.ceil(vp.height);
    try { await pg.p.render({ canvasContext: c.getContext('2d'), viewport: vp, background: '#ffffff' }).promise; this.images.set(key, c); } catch (e) { /* white */ }
    this.busy.delete(key);
  }
  state() { const G = this.g || this.geometry(); return { kind: this.kind, page: this.page, zoom: G.zoom, x: G.x, y: G.y, touched: this.touched }; }
  hide() { this.s.cv.classList.add('gone'); }
  destroy() { window.removeEventListener('resize', this.onResize); if (this.ro) this.ro.disconnect(); this.s.cv.remove(); try { this.pdf.destroy(); } catch (e) { /* gone */ } }
}

window.OfficeLook = {
  async slides(host, bytes, kind, margins) {
    const L = await pdfjs();
    const pdf = await L.getDocument({ data: bytes, isEvalSupported: false }).promise;
    const l = new SlideLook(host, pdf, kind, margins);
    await l.ready();
    return l;
  },
  async sheet(host, bytes, opts) {
    const book = await readOds(bytes);
    if (!book.sheets.length) return null;
    const l = new SheetLook(host, book, opts);
    await l.ready();
    return l;
  },
  async pages(host, bytes, opts) {
    const L = await pdfjs();
    const pdf = await L.getDocument({ data: bytes, isEvalSupported: false }).promise;
    const l = new PagesLook(host, pdf, opts && opts.zoom);
    await l.ready();
    return l;
  },
  // a text's zoom where it was kept (ODT settings.xml, DOCX word/settings.xml)
  async zoomOf(bytes, ext) {
    try {
      if (ext === 'odt') {
        const f = await unzip(bytes, ['settings.xml']);
        const m = /config:name="ZoomFactor"[^>]*>(\d+)</.exec(new TextDecoder().decode(f['settings.xml'] || new Uint8Array()));
        return m ? +m[1] : 100;
      }
      if (ext === 'docx') {
        const f = await unzip(bytes, ['word/settings.xml']);
        const m = /<w:zoom[^>]*w:percent="(\d+)"/.exec(new TextDecoder().decode(f['word/settings.xml'] || new Uint8Array()));
        return m ? +m[1] : 100;
      }
    } catch (e) { /* as it opens */ }
    return 100;
  },
  // Draw's page margins in an ODG (its first page layout), 1/100 mm: [left, top, right, bottom]
  async marginsOf(bytes, ext) {
    if (!/^(odg|otg)$/.test(ext)) return null;
    try {
      const f = await unzip(bytes, ['styles.xml']);
      const x = xmlOf(f['styles.xml']);
      const pl = x && x.getElementsByTagNameNS(NS.style, 'page-layout-properties')[0];
      if (!pl) return null;
      const mm = n => Math.round(tw(at(pl, 'fo', n) || '0cm') * 2540 / 1440);
      return [mm('margin-left'), mm('margin-top'), mm('margin-right'), mm('margin-bottom')];
    } catch (e) { return null; }
  },
  readOds, PPTX, PPTY,
};
})();
