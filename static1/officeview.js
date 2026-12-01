/* The ready-made view of an office file with its comments (Round 32). The view is what the
   LibreOffice that saved the file made of it (src/osada1/renditions.rs): a PDF of a text or a
   presentation (pdfview.js draws it), a spreadsheet's sheets as LibreOffice writes them for the
   web (shown here in a grid of osada's: LibreOffice's look, its cells, nothing of the page run).
   Beside it, the file's comments (the view's json part: LibreOffice listed them) and those made
   here that wait to go into the file (src/osada1/comments.rs). A comment is made on words of a
   text (select them), a place on a slide (click it), a cell (click it). Everyone with the file
   open sees each comment at once (the browser's live stream, live.js); when the file is saved
   and its view made again, the view here follows.

   new OfficeView(host, {rendition, name, kind, office, frameUrl, light}): kind 'doc', 'slides' or
   'sheet'; office() the office's own page; frameUrl the office's page to hold behind the view
   (Round 34), light(box) osada's light reader of the file. editHere(), dirty(), save(), pop(),
   destroy(). */
part('officeview', ({ PdfView }) => {
  const norm = s => String(s || '').replace(/\s+/g, ' ').trim();
  const PT_PER_MM = 72 / 25.4;

  /* ================= a spreadsheet's view ================= */
  // what of LibreOffice's web page is shown: tables, their cells and their text's formatting;
  // nothing that runs, loads, or links anywhere
  const INLINE = new Set(['B', 'I', 'U', 'S', 'STRIKE', 'SUP', 'SUB', 'EM', 'STRONG', 'SPAN', 'FONT', 'A', 'P', 'DIV', 'BR', 'IMG']);
  const STYLE_OK = /^(border(-(top|right|bottom|left))?(-(width|style|color))?|color|background(-color)?|font-(weight|style|size|family)|text-(align|decoration)|vertical-align|white-space)$/;
  const VALUE_OK = /^[#a-z0-9 .,%"'-]+$/i;
  function cleanStyle(s) {
    const out = [];
    for (const decl of String(s || '').split(';')) {
      const i = decl.indexOf(':');
      if (i < 0) continue;
      const k = decl.slice(0, i).trim().toLowerCase(), v = decl.slice(i + 1).trim();
      if (STYLE_OK.test(k) && VALUE_OK.test(v) && !/url|expression|\\/i.test(v) && v.length < 120) out.push(k + ':' + v);
    }
    return out.join(';');
  }
  const color = v => (/^#[0-9a-f]{3,8}$/i.test(v || '') ? v : null);
  function cleanInline(node, into) {
    for (const n of node.childNodes) {
      if (n.nodeType === 3) { into.appendChild(document.createTextNode(n.nodeValue)); continue; }
      if (n.nodeType !== 1) continue;
      const tag = n.tagName.toUpperCase();
      if (tag === 'COMMENT' || (tag === 'A' && /comment-indicator/.test(n.getAttribute('class') || ''))) continue;
      if (!INLINE.has(tag)) { cleanInline(n, into); continue; }
      if (tag === 'BR') { into.appendChild(document.createElement('br')); continue; }
      if (tag === 'IMG') {
        const src = n.getAttribute('src') || '';
        if (/^data:image\/(png|jpeg|gif|webp);/i.test(src)) into.appendChild(h('img', { src, alt: '' }));
        continue;
      }
      const el = document.createElement(tag === 'FONT' || tag === 'A' ? 'span' : tag.toLowerCase());
      if (tag === 'FONT') {
        const c = color(n.getAttribute('color'));
        if (c) el.style.color = c;
        const face = n.getAttribute('face');
        if (face && /^[\w ,"'-]+$/.test(face)) el.style.fontFamily = face;
      }
      const st = cleanStyle(n.getAttribute('style'));
      if (st) el.setAttribute('style', (el.getAttribute('style') || '') + ';' + st);
      cleanInline(n, el);
      into.appendChild(el);
    }
  }
  const colName = c => { let s = ''; for (let n = c + 1; n > 0; n = Math.floor((n - 1) / 26)) s = String.fromCharCode(65 + ((n - 1) % 26)) + s; return s; };

  class SheetView {
    /* html: LibreOffice's web page of the sheets; grid: their places (the json part's) */
    constructor(host, html, grid, opts) {
      this.host = host;
      this.opts = opts || {};
      const doc = new DOMParser().parseFromString(html, 'text/html');
      const tables = Array.from(doc.body.querySelectorAll('table')).filter(t => !t.parentElement.closest('table'));
      this.sheets = tables.map((t, i) => this.build(t, (grid || [])[i] || null, i));
      this.tabs = h('div', { class: 'sv-tabs' });
      this.scroll = h('div', { class: 'sv-scroll' });
      this.el = h('div', { class: 'sv' }, this.scroll, this.sheets.length > 1 ? this.tabs : null);
      this.sheets.forEach((s, i) => this.tabs.appendChild(h('button', { class: 'sv-tab', text: s.name, onclick: () => this.show(i) })));
      clear(host).appendChild(this.el);
      this.show(0);
      this.scroll.addEventListener('click', e => {
        const td = e.target.closest('td[data-cell]');
        if (!td || !this.cur) return;
        this.pick(td);
      });
    }
    build(t, g, i) {
      const name = (g && g.name) || 'Sheet' + (i + 1);
      const rows = [], cols = [];
      if (g) {
        const hr = new Set(g.hiddenRows || []), hc = new Set(g.hiddenCols || []);
        for (let r = g.r0; r <= g.r1; r++) if (!hr.has(r)) rows.push(r);
        for (let c = g.c0; c <= g.c1; c++) if (!hc.has(c)) cols.push(c);
      }
      const table = h('table', { class: 'sv-grid' });
      const cg = h('colgroup', {}, h('col', { class: 'sv-rhcol' }));
      for (const c of t.querySelectorAll('colgroup, col')) {
        if (c.tagName === 'COLGROUP' && c.querySelector('col')) continue;
        const span = Math.min(Number(c.getAttribute('span')) || 1, 1024), w = Number(c.getAttribute('width')) || 0;
        for (let k = 0; k < span; k++) cg.appendChild(h('col', w ? { style: { width: w + 'px' } } : {}));
      }
      table.appendChild(cg);
      const head = h('tr', {}, h('th', { class: 'sv-corner' }));
      const body = h('tbody');
      const taken = [];   // rows below take cells of rowspans
      let ri = 0, width = 0, fits = !!g;
      for (const tr of t.querySelectorAll(':scope > tbody > tr, :scope > tr, :scope > thead > tr')) {
        const row = rows[ri];
        const out = h('tr', {}, h('th', { class: 'sv-rh', text: row !== undefined ? String(row + 1) : '' }));
        const busy = taken[ri] || (taken[ri] = new Set());
        let ci = 0;
        for (const td of tr.children) {
          if (td.tagName !== 'TD' && td.tagName !== 'TH') continue;
          while (busy.has(ci)) ci++;
          const cs = Math.min(Number(td.getAttribute('colspan')) || 1, 1024), rs = Math.min(Number(td.getAttribute('rowspan')) || 1, 100000);
          const cell = document.createElement('td');
          if (cs > 1) cell.colSpan = cs;
          if (rs > 1) cell.rowSpan = rs;
          const al = (td.getAttribute('align') || '').toLowerCase();
          if (/^(left|right|center|justify)$/.test(al)) cell.style.textAlign = al;
          const va = (td.getAttribute('valign') || '').toLowerCase();
          if (/^(top|middle|bottom)$/.test(va)) cell.style.verticalAlign = va;
          const bg = color(td.getAttribute('bgcolor'));
          if (bg) cell.style.background = bg;
          const st = cleanStyle(td.getAttribute('style'));
          if (st) cell.setAttribute('style', (cell.getAttribute('style') || '') + ';' + st);
          const hgt = Number(td.getAttribute('height'));
          if (hgt > 0 && hgt < 2000) cell.style.height = hgt + 'px';
          cleanInline(td, cell);
          if (row !== undefined && cols[ci] !== undefined) cell.dataset.cell = colName(cols[ci]) + (row + 1);
          else fits = false;
          for (let y = 0; y < rs; y++) {
            const b = taken[ri + y] || (taken[ri + y] = new Set());
            for (let x = 0; x < cs; x++) b.add(ci + x);
          }
          ci += cs;
          out.appendChild(cell);
        }
        width = Math.max(width, ci);
        body.appendChild(out);
        ri++;
      }
      for (let k = 0; k < width; k++) head.appendChild(h('th', { class: 'sv-ch', text: cols[k] !== undefined ? colName(cols[k]) : '' }));
      table.appendChild(h('thead', {}, head));
      table.appendChild(body);
      if (g && (ri !== rows.length || width > cols.length)) fits = false;
      return { name, table, fits };
    }
    show(i) {
      const s = this.sheets[i];
      if (!s) { clear(this.scroll).appendChild(h('div', { class: 'viewer-note dim', text: tx('nothing to show') })); return; }
      this.cur = s;
      clear(this.scroll).appendChild(s.table);
      Array.from(this.tabs.children).forEach((b, k) => b.classList.toggle('on', k === i));
      if (this.opts.onShow) this.opts.onShow(s);
    }
    sheetIndex(name) { return this.sheets.findIndex(s => s.name === name); }
    cellEl(sheet, cell) {
      const s = this.sheets[this.sheetIndex(sheet)];
      return s ? s.table.querySelector(`td[data-cell="${cell}"]`) : null;
    }
    pick(td) {
      if (!this.cur.fits) return;
      this.scroll.querySelectorAll('td.sv-picked').forEach(x => x.classList.remove('sv-picked'));
      td.classList.add('sv-picked');
      if (this.opts.onPick) this.opts.onPick({ sheet: this.cur.name, cell: td.dataset.cell }, td);
    }
    destroy() {}
  }

  /* ================= the view and its comments ================= */
  const OV_ID = { n: 0 };
  const when = at => {
    if (typeof at === 'number') return new Date(at).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' });
    const m = /^(\d{4})-(\d\d)-(\d\d)T(\d\d):(\d\d)/.exec(at || '');
    if (m) return `${m[1]}-${m[2]}-${m[3]} ${m[4]}:${m[5]}`;
    return String(at || '').replace(/,\d+$/, '');
  };
  // a comment's text, with @someone marked
  function textEl(s) {
    const el = h('div', { class: 'ov-text' });
    const parts = String(s || '').split(/(@[A-Za-z0-9._-]{1,64})/);
    parts.forEach((p, i) => el.appendChild(i % 2 ? h('b', { class: 'ov-at', text: p }) : document.createTextNode(p)));
    return el;
  }

  class OfficeView {
    constructor(host, src) {
      this.id = ++OV_ID.n;
      this.host = host;
      this.src = src;
      this.kind = src.kind;
      this.gone = false;
      this.comments = src.rendition.replace('/api/rendition/', '/api/comments/');
      const rest = src.rendition.replace(/^\/api\/rendition\//, '').split('/');
      this.loc = rest[0];
      this.path = rest.slice(1).map(decodeURIComponent).join('/');
      this.meta = { comments: [] };
      this.queue = [];
      this.may = { comment: false, resolve: false };
      this.me = null;
      this.people = null;
      this.open = null;      // the thread picked
      this.draft = null;     // a new comment's place
      this.showResolved = false;
      this.marks = new Map();   // page n → [{key, left, top, waiting}]
      this.content = h('div', { class: 'ov-content' });
      this.side = h('div', { class: 'ov-side' });
      this.toggle = h('button', { class: 'ov-toggle', onclick: () => this.el.classList.toggle('ov-side-open') });
      this.float = h('button', { class: 'ov-float', hidden: true, text: tx('comment'), onmousedown: e => e.preventDefault(), onclick: () => this.startDraft() });
      this.el = h('div', { class: 'ov' }, this.content, this.side, this.toggle, this.float);
      clear(host).appendChild(this.el);
      this.frame = null;      // LibreOffice behind the view (Round 34)
      this.lightView = null;  // osada's light reader, while the file has no view
      this.ready = this.load(true);
      this.live();
    }

    /* ---- LibreOffice behind the view (Round 34; the tab's one, viewer.js officeHost) ---- */
    startFrame() {
      if (this.frame || this.gone || !this.src.frameUrl || !behindOk()) return this.frame;
      this.frame = officeHost.forFile(this.loc, this.path, this.src.frameUrl, {
        ready: () => this.frameReady(),
        cannot: () => this.frameGone(),
        failed: () => this.frameGone(),
        leave: m => navigate(m.to),
        // osada's page of the file (Round 36: the office came first, over it: it goes aside)
        view: () => { if (!this.frame || !this.frame.shown) return; if (this.firstShown) { this.firstShown = false; this.frame.hide(); this.resumeLook(); } else history.back(); },
      });
      return this.frame;
    }
    // ready behind the view; with no view yet, the view it makes is looked for (the stream may be away)
    frameReady() {
      if (this.lightNote && this.frame) {
        this.lightNote.replaceChildren(tx("a quick reading by osada; LibreOffice has it open:") + ' ',
          h('button', { class: 'ov-light-go', text: tx('its exact view'), onclick: () => this.openOffice() }));
        clearTimeout(this.again);
        this.again = setTimeout(() => this.load(false).catch(() => {}), 12000);
      }
    }
    // it cannot (macros or a password to ask about, no isolation) or LibreOffice stopped
    frameGone() {
      const f = this.frame;
      if (!f) return;
      this.frame = null;
      const wasShown = f.shown;
      if (wasShown) f.hide();
      officeHost.release(f);
      if (wasShown) { this.resumeLook(); this.src.office(); }
    }
    /* edit: LibreOffice shown and turned into the editor (false: not here, the office's page);
       not edit(): this.edit is the page's look at the file */
    editHere() {
      const f = this.startFrame();
      if (!f) return false;
      this.showFrame();
      f.edit();
      return true;
    }
    /* Round 36: the office at once, over the page (the page of a spreadsheet or a text on a computer):
       no step of the page's own, the browser's back leaves the file */
    officeNow() {
      const f = this.startFrame();
      if (!f) return false;
      this.firstShown = true;
      this.pauseLook();
      f.show();
      return true;
    }
    openOffice() {
      if (this.frame && this.frame.ready) this.showFrame();
      else this.src.office();
    }
    // over the whole window; the browser's back hides it again (a step of this page's own)
    showFrame() {
      if (this.frame.shown) return;
      this.pauseLook();
      history.pushState({ officeFrame: 1 }, '', location.href);
      this.frame.show();
    }
    pop() {
      if (!this.frame || !this.frame.shown || this.firstShown) return false;
      this.frame.hide();
      this.resumeLook();
      return true;
    }
    dirty() { return !!(this.frame && this.frame.dirty); }
    save() { return this.frame ? this.frame.save() : Promise.resolve(); }
    // the frame says who is in the file while it shows: this page's look at it waits
    pauseLook() { if (this.looking === false) return; this.looking = false; this.close(this.edit); this.edit = null; }
    resumeLook() { if (this.looking !== false || this.gone) return; this.looking = true; if (this.openLook) this.openLook(); }

    /* no view yet: osada's light reader at once; LibreOffice behind makes the view (Round 34) */
    noView() {
      const can = !!this.src.frameUrl && behindOk();
      this.lightNote = h('div', { class: 'viewer-note dim ov-light-note' },
        can ? tx("a quick reading by osada; LibreOffice's exact view comes in a moment") : tx("a quick reading by osada; LibreOffice's exact view is in the office:") + ' ',
        can ? null : h('button', { class: 'ov-light-go', text: tx('open it in the office'), onclick: () => this.openOffice() }));
      const box = h('div', { class: 'ov-light' });
      clear(this.content).append(this.lightNote, box);
      this.content.classList.add('ov-lit');
      if (this.src.light) {
        this.src.light(box).then(v => { if (this.gone || !this.lightNote) v.destroy(); else this.lightView = v; },
          e => { if (!this.gone) clear(box).appendChild(h('div', { class: 'viewer-note dim', text: txErr(e.message) })); });
      }
      if (can) this.startFrame();
      return this.loadQueue();
    }
    dropLight() {
      if (!this.lightNote) return;
      if (this.lightView) this.lightView.destroy();
      this.lightView = null;
      this.lightNote = null;
      clear(this.content);
      this.content.classList.remove('ov-lit');
    }

    /* ---- loading: the view, its comments, the waiting ones ---- */
    async load(first) {
      const info = await (await fetch(this.src.rendition, { credentials: 'same-origin', cache: 'no-store' })).json();
      if (this.gone) return;
      const parts = info.parts || [];
      this.etag = info.etag;
      // the view's page is there but not yet what goes with it: again in a moment
      if (!first && !parts.includes('json') && this.tried !== info.etag) { this.tried = info.etag; clearTimeout(this.again); this.again = setTimeout(() => this.load(false).catch(() => {}), 3000); }
      if (parts.includes('json') || parts.includes('pdf') || parts.includes('html')) this.shown = info.etag;
      let meta = { comments: [] };
      if (parts.includes('json')) {
        try { meta = await (await fetch(this.src.rendition + '?part=json', { credentials: 'same-origin', cache: 'no-cache' })).json(); } catch (e) { /* none */ }
      }
      this.meta = meta && Array.isArray(meta.comments) ? meta : { comments: [] };
      const keep = this.view && this.view.box ? this.view.box.scrollTop : this.view && this.view.scroll ? this.view.scroll.scrollTop : 0;
      if (this.view) { this.view.destroy(); this.view = null; }
      if (parts.includes('pdf') || parts.includes('html')) this.dropLight();
      if (parts.includes('pdf')) {
        const bytes = new Uint8Array(await (await fetch(this.src.rendition + '?part=pdf', { credentials: 'same-origin', cache: 'no-cache' })).arrayBuffer());
        if (this.gone) return;
        this.view = new PdfView(this.content, bytes, { onDrawn: (n, el) => this.markPage(n, el) });
        await this.view.ready;
        if (this.gone) return;
        await this.pdfPlaces();
        if (keep) this.view.box.scrollTop = keep;
        this.view.box.addEventListener('mouseup', () => setTimeout(() => this.selected(), 0));
        this.view.box.addEventListener('touchend', () => setTimeout(() => this.selected(), 300));
        this.view.box.addEventListener('click', e => this.slideClick(e));
      } else if (parts.includes('html')) {
        const html = await (await fetch(this.src.rendition + '?part=html', { credentials: 'same-origin', cache: 'no-cache' })).text();
        if (this.gone) return;
        this.view = new SheetView(this.content, html, this.meta.grid, { onPick: (at, td) => this.cellPicked(at, td), onShow: () => this.markCells() });
        if (keep) this.view.scroll.scrollTop = keep;
      } else if (first && this.src.office) {
        // Round 34: no view yet: osada's light reader at once, not the office's page (6-8 s)
        await this.noView();
        return;
      }
      await this.loadQueue();
      // with a view: LibreOffice behind it, once the person stays on it a moment
      if (first) { clearTimeout(this.behind); this.behind = setTimeout(() => this.startFrame(), 1500); }
    }
    async loadQueue() {
      let r = null;
      try { r = await api('GET', this.comments + (this.people ? '' : '?people=1')); } catch (e) { r = null; }
      if (this.gone || !r) { this.render(); return; }
      this.queue = r.ops || [];
      this.may = r.may || this.may;
      this.me = r.me || this.me;
      if (r.people) this.people = r.people;
      this.render();
    }

    /* where each of the file's comments is in the PDF: LibreOffice put them in as annotations */
    async pdfPlaces() {
      const pdf = this.view.pdf;
      this.sizes = [];
      const annots = [];
      const want = this.meta.comments.length > 0 && this.kind === 'doc';
      for (let n = 1; n <= pdf.numPages; n++) {
        const page = await pdf.getPage(n);
        this.sizes[n] = page.getViewport({ scale: 1 });
        if (!want) continue;
        for (const a of await page.getAnnotations()) {
          if (a.subtype !== 'Text') continue;
          annots.push({ page: n, rect: a.rect, text: (a.contentsObj && a.contentsObj.str) || '', title: (a.titleObj && a.titleObj.str) || '', used: false });
        }
      }
      for (const c of this.meta.comments) {
        if (this.kind === 'doc') {
          const t = String(c.text || '').replace(/\r\n?/g, '\n');
          const a = annots.find(x => !x.used && x.text.replace(/\r\n?/g, '\n') === t && x.title.startsWith(c.author || ''));
          if (a) { a.used = true; c.page = a.page; c.rect = a.rect; }
        } else if (c.where && c.where.page) {
          const x = (c.where.x || 0) * PT_PER_MM, y = (c.where.y || 0) * PT_PER_MM, H = this.sizes[c.where.page] ? this.sizes[c.where.page].height : 0;
          c.page = c.where.page;
          c.rect = [x, H - y - 16, x + 16, H - y];
        }
      }
    }

    /* ---- the threads: the file's comments with the waiting ones ---- */
    threads() {
      const list = [];
      const byKey = new Map();
      const roots = [];
      const cs = this.meta.comments || [];
      // Word's files keep no answers of LibreOffice's: an answer there is a comment at the same place
      let prev = null;
      for (const c of cs) {
        let parent = c.parent && byKey.get(c.parent);
        if (!parent && this.kind === 'doc' && !c.parent && !c.quote && prev && prev.rect && c.rect && c.page === prev.page && Math.abs(c.rect[0] - prev.rect[0]) < 1 && Math.abs(c.rect[1] - prev.rect[1]) < 1) parent = prev;
        if (parent) { parent.replies.push({ author: c.author, at: c.at, text: c.text, key: c.key }); byKey.set(c.key, parent); continue; }
        const t = { key: c.key, author: c.author, at: c.at, text: c.text, resolved: !!c.resolved, quote: c.quote || '', where: c.where || null, page: c.page, rect: c.rect, replies: (c.replies || []).map(r => ({ ...r })), waiting: false, ops: [] };
        byKey.set(c.key, t);
        roots.push(t);
        prev = t;
      }
      for (const op of this.queue) {
        const late = !!op.applied;
        if (op.kind === 'add') {
          const a = op.anchor || {};
          const t = { key: op.id, op, author: op.name, at: op.at, text: op.text, resolved: false, quote: a.quote || '', where: a.sheet ? { sheet: a.sheet, cell: a.cell } : a.x !== undefined ? { page: a.page, x: a.x, y: a.y } : null, page: a.page, rect: a.rect, replies: [], waiting: late ? 'in' : 'wait', ops: [] };
          if (!t.rect && t.where && t.where.x !== undefined && this.sizes && this.sizes[t.page]) { const x = t.where.x * PT_PER_MM, y = t.where.y * PT_PER_MM, H = this.sizes[t.page].height; t.rect = [x, H - y - 16, x + 16, H - y]; }
          byKey.set(op.id, t);
          if (op.key) byKey.set(op.key, t);
          roots.push(t);
          continue;
        }
        const t = byKey.get(op.target);
        if (!t) continue;
        if (op.kind === 'reply') t.replies.push({ author: op.name, at: op.at, text: op.text, op, waiting: late ? 'in' : 'wait' });
        else t.ops.push(op);
      }
      for (const t of roots) {
        const last = t.ops.filter(o => o.kind !== 'delete').pop();
        if (last) t.resolved = last.kind === 'resolve';
        t.deleting = t.ops.some(o => o.kind === 'delete');
        list.push(t);
      }
      const sheetOrder = n => (this.view && this.view.sheetIndex ? this.view.sheetIndex(n) : 0);
      const pos = t => {
        if (this.kind === 'sheet' && t.where) { const m = /^([A-Z]+)(\d+)$/.exec(t.where.cell || '') || []; return [sheetOrder(t.where.sheet), Number(m[2]) || 0, (m[1] || '').length, m[1] || '']; }
        return [t.page || 1e9, t.rect ? -t.rect[3] : 0, t.rect ? t.rect[0] : 0, ''];
      };
      list.sort((a, b) => { const x = pos(a), y = pos(b); for (let i = 0; i < 4; i++) if (x[i] !== y[i]) return x[i] < y[i] ? -1 : 1; return 0; });
      return list;
    }

    /* ---- the margin ---- */
    render() {
      if (this.gone) return;
      const all = this.threads();
      this.list = all;
      const shown = all.filter(t => this.showResolved || !t.resolved || t.key === this.open);
      const n = all.filter(t => !t.resolved).length;
      this.toggle.textContent = n ? tx('comments ({n})', { n }) : tx('comments');
      const hint = this.kind === 'doc' ? tx('select words in the text to comment on them') : this.kind === 'sheet' ? tx('click a cell to comment on it') : tx('click “on a slide”, then the place');
      const head = h('div', { class: 'ov-head' },
        h('b', { text: tx('comments') }),
        this.who ? h('span', { class: 'dim ov-who', text: this.who }) : null,
        all.some(t => t.resolved) ? h('label', { class: 'ov-res' }, h('input', { type: 'checkbox', checked: this.showResolved, onchange: e => { this.showResolved = e.target.checked; this.render(); } }), ' ' + tx('resolved too')) : null);
      const kids = [head];
      if (this.draft) kids.push(this.composer());
      else if (this.may.comment) {
        kids.push(h('div', { class: 'ov-hint dim' }, hint, this.kind === 'slides' ? h('button', { class: 'ov-place' + (this.placing ? ' on' : ''), text: tx('on a slide'), onclick: () => { this.placing = !this.placing; this.el.classList.toggle('ov-placing', this.placing); this.render(); } }) : null));
      }
      if (!shown.length && !this.draft) kids.push(h('div', { class: 'dim ov-none', text: tx('no comments') }));
      for (const t of shown) kids.push(this.card(t));
      clear(this.side).append(...kids.filter(Boolean));
      this.markAll();
    }
    whereOf(t) {
      if (t.quote) return '“' + norm(t.quote).slice(0, 80) + (norm(t.quote).length > 80 ? '…' : '') + '”';
      if (t.where && t.where.cell) return (this.view && this.view.sheets && this.view.sheets.length > 1 ? t.where.sheet + '!' : '') + t.where.cell;
      if (t.where && t.where.page) return tx('slide {n}', { n: t.where.page });
      if (t.page) return tx('page {n}', { n: t.page });
      return '';
    }
    card(t) {
      const mine = op => op && this.me && op.by === this.me.user && !op.applied;
      const state = w => (w === 'wait' ? h('span', { class: 'ov-wait', text: tx('waits for the file'), title: tx('it goes into the file when someone edits it in the office') }) : w === 'in' ? h('span', { class: 'ov-wait', text: tx('in the file') }) : null);
      const entry = (x, top) => h('div', { class: 'ov-entry' + (top ? ' ov-top' : '') },
        h('div', { class: 'ov-by' }, h('b', { text: x.author || tx('someone') }), ' ', h('span', { class: 'dim', text: when(x.at) }), ' ', state(x.waiting),
          mine(x.op) ? h('button', { class: 'link ov-back', text: tx('take back'), onclick: e => { e.stopPropagation(); this.send({ kind: 'delete', target: x.op.id }); } }) : null),
        textEl(x.text));
      const acts = [];
      if (this.may.comment && !t.deleting) acts.push(h('button', { class: 'link', text: tx('answer'), onclick: e => { e.stopPropagation(); this.replyTo = t.key; this.open = t.key; this.render(); } }));
      if (this.may.resolve && !t.waiting && !t.deleting) {
        if (this.kind === 'doc') acts.push(h('button', { class: 'link', text: t.resolved ? tx('reopen') : tx('resolve'), onclick: e => { e.stopPropagation(); if (!t.resolved && this.open === t.key) this.open = null; this.send({ kind: t.resolved ? 'reopen' : 'resolve', target: t.key }); } }));
        else acts.push(h('button', { class: 'link', text: tx('done'), title: tx('removes it from the file (a note or a slide\'s comment has no resolved state)'), onclick: e => { e.stopPropagation(); this.send({ kind: 'resolve', target: t.key }); } }));
        if (this.kind === 'doc') acts.push(h('button', { class: 'link', text: tx('delete'), onclick: e => { e.stopPropagation(); if (confirm(tx('Delete this comment and its answers from the file?'))) this.send({ kind: 'delete', target: t.key }); } }));
      }
      const card = h('div', { class: 'ov-card' + (t.key === this.open ? ' on' : '') + (t.resolved ? ' ov-resolved' : '') + (t.waiting ? ' ov-waiting' : '') + (t.deleting ? ' ov-deleting' : ''), onclick: () => this.pick(t.key) },
        h('div', { class: 'ov-where dim', text: this.whereOf(t) + (t.resolved ? ' · ' + tx('resolved') : '') + (t.deleting ? ' · ' + tx('to be deleted') : '') }),
        entry(t, true), ...t.replies.map(r => entry(r, false)),
        acts.length ? h('div', { class: 'ov-acts' }, acts) : null,
        this.replyTo === t.key ? this.composer(t) : null);
      card.dataset.key = t.key;
      return card;
    }
    /* a new comment (or an answer to `t`): its text, with @someone from those who can open the file */
    composer(t) {
      const ta = h('textarea', { class: 'ov-input', rows: 3, placeholder: t ? tx('your answer') : tx('your comment; @name tells someone') });
      const pick = h('div', { class: 'ov-people', hidden: true });
      const send = h('button', { class: 'primary', text: t ? tx('answer') : tx('comment') });
      const cancel = h('button', { text: tx('cancel'), onclick: e => { e.stopPropagation(); this.replyTo = null; this.draft = null; this.clearPick(); this.render(); } });
      const people = () => (this.people || []).filter(p => !this.me || p.user !== this.me.user);
      ta.addEventListener('input', () => {
        const m = /@([A-Za-z0-9._-]*)$/.exec(ta.value.slice(0, ta.selectionStart));
        const list = m ? people().filter(p => p.user.startsWith(m[1].toLowerCase()) || p.name.toLowerCase().split(/\s+/).some(w => w.startsWith(m[1].toLowerCase()))).slice(0, 6) : [];
        pick.hidden = !list.length;
        clear(pick).append(...list.map(p => h('button', { class: 'link', text: `${p.name} (@${p.user})`, onmousedown: e => e.preventDefault(), onclick: e => {
          e.stopPropagation();
          const at = ta.selectionStart, before = ta.value.slice(0, at).replace(/@([A-Za-z0-9._-]*)$/, '@' + p.user + ' ');
          ta.value = before + ta.value.slice(at);
          ta.selectionStart = ta.selectionEnd = before.length;
          pick.hidden = true;
          ta.focus();
        } })));
      });
      ta.addEventListener('keydown', e => { if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) send.click(); if (e.key === 'Escape') cancel.click(); });
      send.onclick = async e => {
        e.stopPropagation();
        const text = ta.value.trim();
        if (!text) { ta.focus(); return; }
        const names = new Set((text.match(/@([A-Za-z0-9._-]{1,64})/g) || []).map(x => x.slice(1).toLowerCase()));
        const mentions = people().filter(p => names.has(p.user)).map(p => p.user);
        send.disabled = true;
        const ok = await this.send(t ? { kind: 'reply', target: t.key, text, mentions } : { kind: 'add', anchor: this.draft, text, mentions });
        send.disabled = false;
        if (ok) { this.replyTo = null; this.draft = null; this.clearPick(); this.render(); }
      };
      const box = h('div', { class: 'ov-compose', onclick: e => e.stopPropagation() },
        !t && this.draft ? h('div', { class: 'ov-where dim', text: this.whereOf({ quote: this.draft.quote, where: this.draft.cell ? this.draft : this.draft.x !== undefined ? { page: this.draft.page } : null, page: this.draft.page }) }) : null,
        ta, pick, h('div', { class: 'ov-acts' }, send, cancel));
      setTimeout(() => ta.focus(), 0);
      return box;
    }
    async send(body) {
      try {
        const r = await api('POST', this.comments, body);
        if (r && r.not_shared && r.not_shared.length) toast(tx('not told (they cannot open this file): {who}', { who: r.not_shared.join(', ') }), 'warn');
        await this.loadQueue();
        return true;
      } catch (e) { fail(e); return false; }
    }

    /* ---- picking a place for a new comment ---- */
    selected() {
      if (this.kind !== 'doc' || !this.may.comment) return;
      const sel = window.getSelection();
      const text = sel && !sel.isCollapsed ? norm(sel.toString()) : '';
      const pageEl = text && sel.anchorNode ? (sel.anchorNode.nodeType === 1 ? sel.anchorNode : sel.anchorNode.parentElement).closest('.pdf-page') : null;
      if (!pageEl || !this.view.box.contains(pageEl)) { this.float.hidden = true; return; }
      const n = Number(pageEl.dataset.n), size = this.sizes[n];
      const range = sel.getRangeAt(0), r = range.getBoundingClientRect(), pr = pageEl.getBoundingClientRect();
      const s = pr.width / size.width;
      const layer = pageEl.querySelector('.textLayer');
      let before = '', after = '';
      try {
        const a = document.createRange(); a.setStart(layer, 0); a.setEnd(range.startContainer, range.startOffset); before = norm(a.toString()).slice(-40);
        const b = document.createRange(); b.setStart(range.endContainer, range.endOffset); b.setEnd(layer, layer.childNodes.length); after = norm(b.toString()).slice(0, 40);
      } catch (e) { /* without */ }
      const x0 = (r.left - pr.left) / s, x1 = (r.right - pr.left) / s, top = (r.top - pr.top) / s, bottom = (r.bottom - pr.top) / s;
      this.pending = { page: n, quote: text.slice(0, 300), before, after, rect: [x0, size.height - bottom, x1, size.height - top].map(v => Math.round(v * 10) / 10) };
      const cr = this.el.getBoundingClientRect();
      this.float.style.left = Math.max(4, Math.min(r.right - cr.left, cr.width - 90)) + 'px';
      this.float.style.top = Math.max(4, r.bottom - cr.top + 6) + 'px';
      this.float.hidden = false;
    }
    slideClick(e) {
      if (this.kind !== 'slides' || !this.placing || !this.may.comment) return;
      const pageEl = e.target.closest('.pdf-page');
      if (!pageEl) return;
      const n = Number(pageEl.dataset.n), size = this.sizes[n], pr = pageEl.getBoundingClientRect();
      const s = pr.width / size.width, x = (e.clientX - pr.left) / s, y = (e.clientY - pr.top) / s;
      this.placing = false;
      this.el.classList.remove('ov-placing');
      this.draft = { page: n, x: Math.round(x / PT_PER_MM * 10) / 10, y: Math.round(y / PT_PER_MM * 10) / 10, rect: [x, size.height - y - 16, x + 16, size.height - y] };
      this.el.classList.add('ov-side-open');
      this.render();
    }
    cellPicked(at) {
      if (!this.may.comment) return;
      const t = this.list && this.list.find(x => x.where && x.where.sheet === at.sheet && x.where.cell === at.cell);
      if (t) { this.pick(t.key); return; }
      this.pending = at;
      this.startDraft();
    }
    startDraft() {
      if (!this.pending) return;
      this.draft = this.pending;
      this.pending = null;
      this.float.hidden = true;
      this.open = null;
      this.el.classList.add('ov-side-open');
      this.render();
    }
    clearPick() {
      if (this.view && this.view.scroll) this.view.scroll.querySelectorAll('td.sv-picked').forEach(x => x.classList.remove('sv-picked'));
    }

    /* ---- marks on the view, and the thread they belong to ---- */
    pick(key) {
      this.open = key;
      const t = (this.list || []).find(x => x.key === key);
      this.render();
      const card = this.side.querySelector(`.ov-card[data-key="${CSS.escape(key)}"]`);
      if (card) card.scrollIntoView({ block: 'nearest' });
      if (!t) return;
      if (this.kind === 'sheet' && t.where) {
        const i = this.view.sheetIndex(t.where.sheet);
        if (i >= 0 && this.view.cur !== this.view.sheets[i]) this.view.show(i);
        const td = this.view.cellEl(t.where.sheet, t.where.cell);
        if (td) td.scrollIntoView({ block: 'nearest', inline: 'nearest' });
      } else if (t.page && this.view && this.view.pages) {
        const p = this.view.pages[t.page - 1];
        const m = p && p.el.querySelector(`.ov-mark[data-key="${CSS.escape(key)}"]`);
        (m || (p && p.el) || { scrollIntoView() {} }).scrollIntoView({ block: 'center' });
      }
    }
    markAll() {
      if (!this.view) return;
      if (this.kind === 'sheet') { this.markCells(); return; }
      if (this.view.pages) this.view.pages.forEach(p => { if (p.el.querySelector('canvas')) this.markPage(p.n, p.el); });
    }
    markPage(n, el) {
      el.querySelectorAll('.ov-mark').forEach(m => m.remove());
      const size = this.sizes && this.sizes[n];
      if (!size || !this.list) return;
      for (const t of this.list) {
        if (t.page !== n || !t.rect || (t.resolved && !this.showResolved && t.key !== this.open)) continue;
        const m = h('div', { class: 'ov-mark' + (t.waiting ? ' ov-mark-wait' : '') + (t.key === this.open ? ' on' : '') + (t.resolved ? ' ov-mark-res' : ''), title: (t.author || '') + ': ' + norm(t.text).slice(0, 120),
          onclick: e => { e.stopPropagation(); this.el.classList.add('ov-side-open'); this.pick(t.key); } });
        m.dataset.key = t.key;
        m.style.left = (t.rect[0] / size.width * 100) + '%';
        m.style.top = ((size.height - t.rect[3]) / size.height * 100) + '%';
        el.appendChild(m);
      }
    }
    markCells() {
      if (!this.view || !this.view.cur || !this.list) return;
      const s = this.view.cur;
      s.table.querySelectorAll('td.sv-noted').forEach(x => { x.classList.remove('sv-noted', 'sv-noted-wait', 'on'); x.removeAttribute('title'); });
      for (const t of this.list) {
        if (!t.where || t.where.sheet !== s.name) continue;
        const td = s.table.querySelector(`td[data-cell="${t.where.cell}"]`);
        if (!td) continue;
        td.classList.add('sv-noted');
        if (t.waiting) td.classList.add('sv-noted-wait');
        if (t.key === this.open) td.classList.add('on');
        td.title = (t.author || '') + ': ' + norm(t.text).slice(0, 200);
      }
    }

    /* ---- live: this view's session on the file (others see it open; it hears the file) ---- */
    live() {
      const L = window.osadaLive;
      this.edit = null;
      this.conn = L ? L.conn : null;
      const open = () => api('POST', '/api/edit/open', { loc: this.loc, path: this.path, view: true, conn: this.conn }).then(r => { if (this.gone || this.looking === false) { this.close(r.id); return; } this.edit = r.id; this.whoFrom(r.who); }, () => {});
      this.openLook = open;
      open();
      this.beat = setInterval(() => {
        if (!this.edit) return;
        api('POST', '/api/edit/alive', { id: this.edit, conn: this.conn }).then(r => { if (r && r.known === false && !this.gone && this.looking !== false) { this.edit = null; open(); } else if (r) this.whoFrom(r.who); }, () => {});
      }, 55000);
      if (!L) return;
      this.off = m => {
        if (this.gone || !m) return;
        if (!m.event) {
          if (!('conn' in m)) return;
          const was = this.conn;
          this.conn = m.conn || null;
          if (this.conn && this.conn !== was && this.edit) api('POST', '/api/edit/alive', { id: this.edit, conn: this.conn }).catch(() => {});
          return;
        }
        const d = m.data || {};
        if (!this.edit || d.edit !== this.edit) return;
        if (m.event === 'comments') this.loadQueue();
        // a new view: its parts come one after another (the page, then its comments)
        else if (m.event === 'rendition' && d.etag !== this.shown) { clearTimeout(this.again); this.again = setTimeout(() => this.load(false).catch(() => {}), 1500); }
        else if (m.event === 'who') this.whoFrom(d.who);
        // Round 35: cells someone changes, at once in the sheet's grid (the next view has them all)
        else if (m.event === 'cells') this.cellsIn(d);
      };
      this.unsub = L.on(this.off);
    }
    cellsIn(d) {
      if (!this.view || !this.view.cellEl || !Array.isArray(d.cells)) return;
      for (const o of d.cells) {
        const td = this.view.cellEl(o.s, o.c);
        if (!td) continue;
        td.textContent = o.t || '';
        td.classList.add('sv-live');
        td.title = tx('changed now by {who}', { who: d.user });
        setTimeout(() => td.classList.remove('sv-live'), 2500);
      }
    }
    /* who else has the file open: other people, and this person's other tabs */
    whoFrom(who) {
      const names = [];
      for (const w of who || []) {
        const tabs = (w.tabs || []).filter(t => !t.here);
        if (w.me) { for (const t of tabs) names.push(tx('you, another tab') + (t.view ? '' : ' (' + tx('editing') + ')')); }
        else names.push(w.user + (w.view ? '' : ' (' + tx('editing') + ')'));
      }
      const was = this.who || '';
      this.who = names.length ? tx('here too: {who}', { who: names.join(', ') }) : '';
      if (this.who !== was) this.render();
    }
    close(id) {
      if (!id) return;
      const body = JSON.stringify({ id });
      if (navigator.sendBeacon) navigator.sendBeacon('/api/edit/close', new Blob([body], { type: 'text/plain' }));
      else fetch('/api/edit/close', { method: 'POST', keepalive: true, credentials: 'same-origin', headers: { 'x-shelf': '1', 'content-type': 'text/plain' }, body }).catch(() => {});
    }

    destroy() {
      this.gone = true;
      clearInterval(this.beat);
      clearTimeout(this.again);
      clearTimeout(this.behind);
      if (this.frame) { officeHost.release(this.frame); this.frame = null; }
      if (this.lightView) { this.lightView.destroy(); this.lightView = null; }
      if (this.unsub) this.unsub();
      this.close(this.edit);
      this.edit = null;
      if (this.view) this.view.destroy();
    }
  }

  return { OfficeView, SheetView };
});
