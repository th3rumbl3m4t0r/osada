/* The file viewer, used by the app (/view/…) and by public links (/s/…).
   src = {
     name,                   file name
     raw,                    url of the content
     siblings,               names in the same folder, or null (prev / next, subtitles)
     rawOf(name),            url of a sibling
     md(),                   Promise of the rendered HTML (markdown only), or null: shown as text
     mdOf(text),             the same for a text of its own (a file in an archive), or null
     save(name, bytes),      keeps something taken out of the file next to it, or null
     extract(entries),       writes an archive's entries into a folder next to it -> {n, kept}, or null
     rendition,              url of the office's ready-made views of it (Round 31), or null
     office(),               opens it in the office instead (no ready-made view yet), or null
   }
   Returns {el, prev, next, destroy}; prev / next are sibling names or null. */
'use strict';

const TEXT_MAX = 4 << 20;
const CSV_MAX = 32 << 20;

/* a file's response, or an error that says why not; tells util.js whether home answered */
async function fetchFile(url, o) {
  let r;
  try { r = await fetch(url, Object.assign({ credentials: 'same-origin' }, o)); } catch (e) { setOffline(true); throw new Error(tx('server unreachable')); }
  heard(r);
  if (!r.ok) throw new Error(offline() ? tx('not kept on this device') : r.status + ' ' + r.statusText);
  return r;
}

/* the first `max` bytes as text; truncated when the file is longer. Past the
   browser's cache: Chromium keeps a range as a partial copy and later asks for
   only that length, which cuts a file that has grown since */
async function fetchText(url, max) {
  const r = await fetchFile(url, { cache: 'no-store', headers: { range: 'bytes=0-' + (max - 1) } });
  const total = /\/(\d+)$/.exec(r.headers.get('content-range') || '');
  return { text: await r.text(), truncated: !!total && +total[1] > max, etag: r.headers.get('etag') };
}

/* the whole file, for a part's view; refused past `max` bytes */
async function fetchBuf(url, max) {
  const r = await fetchFile(url, {});
  if (max && +r.headers.get('content-length') > max) throw new Error(tx('too big to show here (over {size}); download it', { size: fmtSize(max) }));
  return new Uint8Array(await r.arrayBuffer());
}

/* Round 31: one viewer per kind of file. Documents, spreadsheets and presentations are LibreOffice's:
   the view it made when the file was last saved (renditions.rs) shows at once; without one the
   file opens in the office. Offline (home away), the light readers below show what they can. */
const OFFICE_VIEW = /^(doc|sheet|slides)$/;

/* Round 32: with the file's comments beside it (officeview.js) */
function officeView(host, src, keep) {
  (async () => {
    const x = await keep.hold('officeview');
    // Round 34: LibreOffice behind the view (src.frameUrl), osada's light reader while there is none
    const v = new x.OfficeView(host, { rendition: src.rendition, name: src.name, kind: kindOf(src.name), office: src.office, frameUrl: src.frameUrl || null,
      light: box => lightView(box, src, keep) });
    keep.shown(v);
    // Round 36: the office itself over the page at once (its look of the file, LibreOffice under it)
    if (src.frameUrl && officeFirst(src.name) && behindOk() && dipLikely()) v.officeNow();
    await v.ready;
    return null;
  })().then(() => {}, e => { if (!keep.gone()) clear(host).appendChild(h('div', { class: 'viewer-note dim', text: txErr(e.message) })); });
}

/* Round 34: LibreOffice behind osada's pages. The office's page in a frame of this page (?embed=1),
   out of sight (transparent, behind the page, inert: no focus, no keys) until a file page shows it:
   while the person reads a file's view LibreOffice has the file open to look at, so that "edit"
   shows it at once and turns it into the editor in place; a folder page has it make the views its
   office files lack. One a tab: the next file opens in the same LibreOffice (office.js openOther),
   with no new start; between pages it waits (parked), and goes after 5 minutes unused. Only where
   it can (behindOk): a computer (a phone has not the memory: about 1 GB), a browser that isolates
   such a frame (Document-Isolation-Policy: Chromium; else it says so and is not tried again this
   session), not turned off in the settings. */
function behindOk() {
  if (!S.me || !S.me.office || offline()) return false;
  // Round 41: osada desktop opens the office in a window of its own (its LibreOffice from the app)
  if (window.OsadaDesktop) return false;
  try { if (localStorage.getItem('osada.behind') === 'off' || sessionStorage.getItem('osada.frame') === 'no') return false; } catch (e) { return false; }
  if ((matchMedia('(pointer: coarse)').matches && !matchMedia('(any-pointer: fine)').matches) || matchMedia('(max-width: 760px)').matches) return false;
  return navigator.deviceMemory === undefined || navigator.deviceMemory >= 4;
}
/* Round 36: a browser that isolates a frame of a page (Document-Isolation-Policy: Chromium 137 and
   later) can hold LibreOffice in osada's pages; another (Firefox, Safari) opens the office's own page */
function dipLikely() {
  try { if (sessionStorage.getItem('osada.frame') === 'no') return false; } catch (e) { /* asked */ }
  const d = navigator.userAgentData;
  return !!(d && (d.brands || []).some(b => /Chrom/.test(b.brand) && +b.version >= 137));
}
/* Round 36: on a computer a spreadsheet's or a text's page (Round 37: a presentation's and a
   drawing's too) is the office itself: osada's look of the
   file at once (drawn as LibreOffice draws it), LibreOffice under it, "edit" in place. Not on a
   phone, not where the settings turned LibreOffice behind pages off, not ?page=1 (osada's own page
   of the file: its view, comments, versions) */
function officeFirst(name) {
  const craft = S.me && craftFor(name);
  if (!craft && (!S.me || !S.me.office || offline() || !/^(doc|sheet|slides)$/.test(kindOf(name)))) return false;
  try { if (!craft && localStorage.getItem('osada.behind') === 'off' || localStorage.getItem('osada.officeFirst') === 'off') return false; } catch (e) { return false; }
  if ((matchMedia('(pointer: coarse)').matches && !matchMedia('(any-pointer: fine)').matches) || matchMedia('(max-width: 760px)').matches) return false;
  return new URLSearchParams(location.search).get('page') !== '1';
}
const officePath = p => '/' + String(p || '').split('/').filter(Boolean).join('/');
class OfficeFrame {
  /* url: the office's page; owner: the page using it now ({ready, cannot, failed, leave, view, made}) */
  constructor(url, owner) {
    this.owner = owner || {};
    this.running = false;   // LibreOffice runs (it said ready once)
    this.ready = false;     // the file wanted is open in it
    this.want = null;       // the file wanted: {loc, path}
    this.shown = false;
    this.editing = false;
    this.wantEdit = false;
    this.gone = false;
    this.state = { modified: false, saving: false, held: '' };
    this.el = h('iframe', { class: 'office-frame', src: url, title: tx('the office'), allow: 'clipboard-read; clipboard-write; fullscreen', tabindex: '-1' });
    this.el.inert = true;
    this.onMsg = e => {
      const m = e.data || {};
      if (this.gone || e.source !== this.el.contentWindow || e.origin !== location.origin || !m.osadaOffice) return;
      const mine = () => !m.path || !this.want || (m.loc === this.want.loc && officePath(m.path) === this.want.path);
      if (m.op === 'ready') {
        this.running = true;
        // a file asked for before LibreOffice ran: now
        if (this.pending) { const p = this.pending; this.pending = null; this.post(Object.assign({ op: 'open' }, p)); }
        if (m.maker || !mine()) { if (this.owner.running) this.owner.running(m); return; }
        this.ready = true;
        this.editing = !m.readOnly;
        if (this.wantEdit) { this.wantEdit = false; this.post({ op: 'edit' }); }
      } else if (m.op === 'editing') this.editing = !!m.ok;
      // shown before its page listened: told again
      if ((m.op === 'look' || m.op === 'ready') && this.shown) this.post({ op: 'shown' });
      else if (m.op === 'state' || m.op === 'saved') {
        this.state = { modified: !!m.modified, saving: !!m.saving, held: m.held || '' };
        if (m.op === 'saved' && this.savedWait) { this.savedWait(); this.savedWait = null; }
      } else if (m.op === 'cannot' || m.op === 'busy') {
        if (m.why === 'isolation') { try { sessionStorage.setItem('osada.frame', 'no'); } catch (x) { /* asked again */ } officeHost.drop(this); }
        if (!mine()) return;
      } else if (m.op === 'failed') officeHost.drop(this);
      if (this.owner[m.op]) this.owner[m.op](m);
      if (this.owner.running && m.op === 'ready') this.owner.running(m);
    };
    addEventListener('message', this.onMsg);
    document.body.appendChild(this.el);
  }
  post(m) { try { this.el.contentWindow.postMessage(Object.assign({ osadaOffice: 1 }, m), location.origin); } catch (e) { /* gone */ } }
  // the file wanted, in this LibreOffice (another file: opened in it, no new start)
  open(loc, path, w, back) {
    path = officePath(path);
    this.want = { loc, path };
    this.ready = false;
    this.editing = false;
    this.wantEdit = false;
    this.state = { modified: false, saving: false, held: '' };
    if (this.running) this.post({ op: 'open', loc, path, w: !!w, back });
    else this.pending = { loc, path, w: !!w, back };
  }
  show() {
    if (this.shown) return;
    this.shown = true;
    this.el.inert = false;
    this.el.classList.add('shown');
    this.el.focus();
    this.post({ op: 'shown' });
  }
  hide() {
    if (!this.shown) return;
    this.shown = false;
    this.el.classList.remove('shown');
    this.el.inert = true;
    this.post({ op: 'hidden' });
  }
  edit() { this.show(); if (this.ready) this.post({ op: 'edit' }); else this.wantEdit = true; }
  get dirty() { return !!(this.state.modified || this.state.saving); }
  save() { return new Promise(res => { this.savedWait = res; this.post({ op: 'save' }); setTimeout(res, 15000); }); }
  destroy() { this.gone = true; removeEventListener('message', this.onMsg); this.el.remove(); }
}
const officeHost = (() => {
  let cur = null, idle = null;
  const IDLE = 5 * 60000;
  const park = f => {
    f.owner = {};
    clearTimeout(idle);
    if (f !== cur) { f.destroy(); return; }
    idle = setTimeout(() => { if (cur === f && !Object.keys(f.owner).length) { cur = null; f.destroy(); } }, IDLE);
  };
  const usable = () => cur && !cur.gone && !cur.shown && !cur.dirty;
  const host = {
    get frame() { return cur; },
    /* a file page's: the tab's LibreOffice with the file open (frameUrl: the office's page for it) */
    forFile(loc, path, frameUrl, owner) {
      clearTimeout(idle);
      const q = new URLSearchParams(frameUrl.split('?')[1] || '');
      const w = q.get('w') === '1', back = q.get('back') || '';
      if (usable()) {
        const f = cur;
        // an edit being finished (saved, its view made): this file after it
        if (f.finishing) { f.afterFinish = () => { f.owner = owner; f.open(loc, path, w, back); }; return f; }
        f.owner = owner;
        const same = f.want && f.want.loc === loc && f.want.path === officePath(path);
        if (same && f.ready && !f.editing) setTimeout(() => { if (f.owner === owner && owner.ready) owner.ready({}); }, 0);
        else if (!same || f.editing) f.open(loc, path, w, back);
        return f;
      }
      // none yet, or the one there is shown or has something unsaved: a new one
      cur = new OfficeFrame(frameUrl, owner);
      cur.want = { loc, path: officePath(path) };
      return cur;
    },
    /* a folder page's: the tab's LibreOffice to make views with (the one there, or one with no file) */
    forViews(owner) {
      clearTimeout(idle);
      if (usable() && !cur.finishing) { const f = cur; f.owner = owner; if (f.running) setTimeout(() => { if (f.owner === owner && owner.running) owner.running({}); }, 0); return f; }
      if (cur) return null;   // busy with a file page's edit: not now
      cur = new OfficeFrame(S.me.office + '?' + new URLSearchParams({ make: '1', embed: '1' }), owner);
      return cur;
    },
    /* the page using it goes: an edit is saved and its view made first (out of sight), then it
       waits for the next page */
    release(f) {
      if (!f || f.gone) return;
      if (f.shown) f.hide();
      if (f.editing || f.dirty) {
        f.finishing = true;
        f.afterFinish = null;
        const t = setTimeout(() => { f.finishing = false; host.drop(f); }, 20000);
        f.owner = { done: () => {
          clearTimeout(t);
          f.finishing = false; f.editing = false; f.ready = false; f.want = null;
          park(f);
          if (f.afterFinish && f === cur) { const a = f.afterFinish; f.afterFinish = null; clearTimeout(idle); a(); }
        } };
        f.post({ op: 'finish' });
        return;
      }
      park(f);
    },
    drop(f) { if (!f) return; if (f === cur) cur = null; f.destroy(); },
  };
  return host;
})();

/* Round 34: views made for a folder's office files that have none (uploads, files from before
   views were made): while the person stays on the folder, the tab's LibreOffice (officeHost) makes
   them one after another; their pages then open at once. For files the person may change. Gives
   {stop(), again()}: again after an upload. */
function viewsBehind(loc, dir) {
  let frame = null, busy = false, stopped = false, timer = null;
  const queue = [], done = new Set();
  const owner = {
    running: () => next(),
    made: m => {
      busy = false;
      done.add(m.path + ' ' + m.etag);
      if (window.viewsTest) window.viewsTest.made.push(m);
      next();
    },
  };
  const stop = () => { stopped = true; clearTimeout(timer); if (frame && frame.owner === owner) officeHost.release(frame); frame = null; };
  function next() {
    if (stopped || busy || !frame || !frame.running || frame.owner !== owner) return;
    const f = queue.shift();
    if (!f) return;
    busy = true;
    frame.post({ op: 'make', loc, path: joinPath(dir, f.name), etag: f.etag });
  }
  async function look() {
    if (stopped || !behindOk()) return;
    if (document.hidden) { timer = setTimeout(look, 10000); return; }
    let r;
    try { r = await api('GET', '/api/renditions/missing/' + loc + encP(dir)); } catch (e) { return; }
    if (stopped) return;
    const fresh = (r.files || []).filter(f => !done.has(joinPath(dir, f.name) + ' ' + f.etag) && !queue.some(x => x.name === f.name));
    if (!fresh.length) return;
    queue.push(...fresh);
    if (!frame) frame = officeHost.forViews(owner);
    next();
  }
  timer = setTimeout(look, 3000);
  return { stop, again: () => { if (stopped) return; clearTimeout(timer); timer = setTimeout(look, 3000); } };
}

/* osada's light reader of an office file (PART_VIEWS) into box: what the file page shows while the
   file has no view of LibreOffice's yet (Round 34) */
function lightView(box, src, keep) {
  const pv = PART_VIEWS[kindOf(src.name)];
  if (!pv) return Promise.reject(new Error(tx('no preview for this kind of file')));
  box.classList.add(...pv.cls.split(' '));
  return keep.hold(typeof pv.part === 'function' ? pv.part(src.name) : pv.part).then(x => pv.show(x, box, src));
}

/* kinds a part shows (util.js loads it when such a file is opened): the part, the class of
   the box it shows in, and show(exports, box, src), which resolves to something with destroy() */
const PART_VIEWS = {
  csv: {
    part: 'csv', cls: 'csv-host',
    async show(x, host, src) {
      const r = await fetchText(src.raw, CSV_MAX);
      if (r.truncated) throw new Error(tx('too big for the table view (over {size}); download it', { size: fmtSize(CSV_MAX) }));
      return new x.CsvGrid(host, r.text, { readonly: true, name: src.name });
    },
  },
  sheet: {
    part: sheetPart, cls: 'csv-host',
    async show(x, host, src) {
      const book = await x.openBook(await fetchBuf(src.raw, CSV_MAX));
      if (book.macros) host.before(h('div', { class: 'viewer-note warn', text: tx('this file has macros: they are not run here, and not kept in an .ods made from it') }));
      return x.SheetGrid.open(host, book, { readonly: true });
    },
  },
  rtf: { part: 'rtf', cls: 'rich-view', show: async (x, host, src) => new x.DocEditor(host, x.RTF.parse(x.RTF.bytesToString(await fetchBuf(src.raw))), { readonly: true }) },
  mail: {
    part: n => (/^(msg|oft)$/.test(extOf(n)) ? 'msg' : 'mail'), cls: 'mail-view',
    async show(x, host, src) {
      const msg = await x.readMail(await fetchBuf(src.raw, 64 << 20));
      if (msg.lost && Object.keys(msg.lost).length) host.before(h('div', { class: 'viewer-note dim', text: tx('not shown here: {what}', { what: Object.keys(msg.lost).map(k => tx(k)).join(', ') }) }));
      return new x.MailView(host, msg, { save: src.save || null });
    },
  },
  pub: {
    part: 'pub', cls: 'rich-view',
    async show(x, host, src) {
      const doc = await x.readPub(await fetchBuf(src.raw));
      host.before(h('div', { class: 'viewer-note dim', text: tx('a Publisher file: its text and pictures, in order; the page layout is not shown. not shown here: {what}', { what: Object.keys(doc.lost).filter(k => !k.startsWith('page layout')).map(k => tx(k)).join(', ') || '-' }) }));
      return new x.DocEditor(host, doc, { readonly: true });
    },
  },
  slides: {
    part: slidesPart, cls: 'slides-view',
    async show(x, host, src) {
      const deck = await x.readDeck(await fetchBuf(src.raw));
      const lost = Object.keys(deck.lost || {});
      if (lost.length) host.before(h('div', { class: 'viewer-note dim', text: tx('not shown here: {what}', { what: lost.map(k => tx(k)).join(', ') }) }));
      if (deck.macros) host.before(h('div', { class: 'viewer-note warn', text: tx('this file has macros: they are not run here, and not kept in an .odp made from it') }));
      return new x.SlideView(host, deck);
    },
  },
  doc: {
    part: docPart, cls: 'rich-view',
    async show(x, host, src) {
      const doc = await x.readDoc(await fetchBuf(src.raw));
      const lost = Object.keys(doc.lost || {});
      if (lost.length) host.before(h('div', { class: 'viewer-note dim', text: tx('not shown here: {what}', { what: lost.map(k => tx(k)).join(', ') }) }));
      if (doc.macros) host.before(h('div', { class: 'viewer-note warn', text: tx('this file has macros: they are not run here, and not kept in an .odt made from it') }));
      return new x.DocEditor(host, doc, { readonly: true });
    },
  },
  archive: {
    part: n => (/^(7z|cb7)$/.test(extOf(n)) ? 'sevenz' : /^(rar|cbr)$/.test(extOf(n)) ? 'rar' : 'archive'), cls: 'part-view',
    show: async (x, host, src) => new x.ArchiveView(host, await x.readArchive(await fetchBuf(src.raw, 512 << 20), src.name), { name: src.name, extract: src.extract || null, md: src.mdOf || null }),
  },
  img: { part: 'img', cls: 'part-view', show: async (x, host, src) => new x.ImgView(host, await x.readImg(await fetchBuf(src.raw, 512 << 20), src.name)) },
  book: { part: 'epub', cls: 'part-view', show: async (x, host, src) => new x.BookView(host, await x.readBook(await fetchBuf(src.raw, 256 << 20))) },
  cal: {
    part: 'cal', cls: 'part-view',
    async show(x, host, src) {
      const t = new TextDecoder().decode(await fetchBuf(src.raw, 64 << 20));
      return /^vc(f|ard)$/.test(extOf(src.name)) ? new x.CardView(host, x.readCards(t)) : new x.CalView(host, x.readCal(t));
    },
  },
  font: { part: 'font', cls: 'part-view', show: async (x, host, src) => new x.FontView(host, await x.readFont(await fetchBuf(src.raw, 64 << 20), src.name)) },
  iwork: { part: 'iwork', cls: 'part-view', show: async (x, host, src) => new x.IworkView(host, await x.readIwork(await fetchBuf(src.raw, 512 << 20))) },
};

function viewer(src) {
  const kind = kindOf(src.name);
  const el = h('div', { class: 'viewer viewer-' + kind });
  const blobs = [];
  // a part's view (PART_VIEWS), and the parts it holds
  let media = null, shown = null, gone = false;
  const parts = holder();
  // Round 54: showing the file anew when it has changed (viewPage asks every 5 s); null: not here
  let again = null;
  const fresh = ver => src.raw + (src.raw.includes('?') ? '&' : '?') + 'v=' + encodeURIComponent(ver);

  function note(msg) { return h('div', { class: 'viewer-note dim', text: msg }); }

  if (kind === 'video' || kind === 'audio') {
    media = h(kind, { controls: true, preload: 'metadata', src: src.raw });
    media.addEventListener('error', () => {
      el.appendChild(note(offline() ? tx('not kept on this device') : tx('the browser cannot play this file (container or codec); download it instead')));
    });
    if (kind === 'video' && src.siblings) {
      // movie.mkv takes movie.vtt, movie.srt, movie.en.srt, movie.cs.vtt …
      const base = stem(src.name);
      src.siblings.filter(n => (extOf(n) === 'vtt' || extOf(n) === 'srt') && stem(n).startsWith(base)).forEach(n => {
        const lang = stem(n).slice(base.length).replace(/^[.\-_ ]+/, '') || tx('subtitles');
        const t = h('track', { kind: 'subtitles', label: lang, srclang: /^[a-z]{2,3}$/i.test(lang) ? lang : null });
        if (extOf(n) === 'vtt') t.src = src.rawOf(n);
        else {
          fetch(src.rawOf(n), { credentials: 'same-origin' }).then(r => r.text()).then(s => {
            const u = URL.createObjectURL(new Blob([srtToVtt(s)], { type: 'text/vtt' }));
            blobs.push(u);
            t.src = u;
          });
        }
        media.appendChild(t);
      });
    }
    el.appendChild(media);
  } else if (kind === 'image') {
    const img = h('img', { src: src.raw, alt: src.name, title: tx('click: actual size / fit') });
    img.addEventListener('click', () => el.classList.toggle('actual'));
    img.addEventListener('error', () => { if (offline()) img.replaceWith(note(tx('not kept on this device'))); });
    el.appendChild(img);
    // the new picture takes the old one's place once loaded: no blink
    again = ver => new Promise(ok => { const n = new Image(); n.onload = n.onerror = () => { img.src = n.src; ok(); }; n.src = fresh(ver); });
  } else if (kind === 'pdf') {
    const fr = h('iframe', { src: src.raw, title: src.name });
    el.appendChild(fr);
    again = async ver => { fr.src = fresh(ver); };
  } else if (kind === 'md' && src.md) {
    const body = h('div', { class: 'md-body' }, note(tx('rendering…')));
    el.appendChild(body);
    again = () => src.md().then(html => { const t = el.scrollTop; body.innerHTML = html; el.scrollTop = t; });
    src.md().then(html => { body.innerHTML = html; }, e => {
      if (!offline()) { clear(body).appendChild(note(txErr(e.message))); return; }
      // rendering needs home: the text as it is
      fetchText(src.raw, TEXT_MAX).then(r => { body.replaceWith(h('pre', { class: 'text-view', text: r.text })); },
        e2 => { clear(body).appendChild(note(txErr(e2.message))); });
    });
  } else if (OFFICE_VIEW.test(kind) && src.rendition && src.office && !offline()) {
    const host = h('div', { class: 'office-view' }, note(tx('loading…')));
    el.appendChild(host);
    officeView(host, src, { hold: n => parts.hold(n), gone: () => gone, shown: v => { if (!v) return; if (gone) v.destroy(); else shown = v; } });
  } else if (PART_VIEWS[kind]) {
    const pv = PART_VIEWS[kind], host = h('div', { class: pv.cls }, note(tx('loading…')));
    el.appendChild(host);
    parts.hold(typeof pv.part === 'function' ? pv.part(src.name) : pv.part)
      .then(x => pv.show(x, host, src))
      .then(v => { if (gone) v.destroy(); else shown = v; }, e => { if (!gone) clear(host).appendChild(note(txErr(e.message))); });
    // the part's view made again in its place; where its scrolled parts were, kept by their class
    again = async () => {
      const at = [...host.querySelectorAll('*')].filter(n => n.scrollTop || n.scrollLeft).map(n => [n.className, n.scrollTop, n.scrollLeft]);
      const x = await parts.hold(typeof pv.part === 'function' ? pv.part(src.name) : pv.part);
      if (gone) return;
      if (shown) { shown.destroy(); shown = null; }
      clear(host);
      const v = await pv.show(x, host, src);
      if (gone) { v.destroy(); return; }
      shown = v;
      await new Promise(r => requestAnimationFrame(r));
      for (const [cls, top, left] of at) {
        const n = typeof cls === 'string' && cls ? host.querySelector('.' + cls.trim().split(/\s+/).map(c => CSS.escape(c)).join('.')) : null;
        if (n) { n.scrollTop = top; n.scrollLeft = left; }
      }
    };
  } else if (kind === 'text' || kind === 'md') {
    const pre = h('pre', { class: 'text-view' }, note(tx('loading…')));
    el.appendChild(pre);
    again = () => fetchText(src.raw, TEXT_MAX).then(r => { const t = el.scrollTop; pre.textContent = r.text; el.scrollTop = t; });
    fetchFile(src.raw, { cache: 'no-store', headers: { range: 'bytes=0-' + (TEXT_MAX - 1) } })
      .then(r => r.text())
      .then(t => {
        pre.textContent = t;
        if (t.length >= TEXT_MAX - 4) el.appendChild(note(tx('only the first {size} are shown', { size: fmtSize(TEXT_MAX) })));
      }, e => { clear(pre).appendChild(note(txErr(e.message))); });
  } else {
    el.appendChild(note(tx('no preview for this kind of file')));
  }

  // prev / next among files of the same kind
  let prev = null, next = null;
  if (src.siblings && (kind === 'image' || kind === 'video' || kind === 'audio')) {
    const same = src.siblings.filter(n => kindOf(n) === kind).sort(nameCmp);
    const i = same.indexOf(src.name);
    if (i > 0) prev = same[i - 1];
    if (i >= 0 && i < same.length - 1) next = same[i + 1];
  }

  return {
    el, prev, next,
    // Round 34: an office file's LibreOffice behind its view: edit there, unsaved there, back
    edit: () => !!(shown && shown.editHere && shown.editHere()),
    dirty: () => !!(shown && shown.dirty && shown.dirty()),
    save: () => (shown && shown.save ? shown.save() : Promise.resolve()),
    pop: () => !!(shown && shown.pop && shown.pop()),
    // Round 54: can it show a changed file anew, and do it (ver: anything new for each version)
    follows: !!again,
    again: ver => (again && !gone ? again(ver) : Promise.resolve()),
    destroy() {
      if (media) { media.pause(); media.removeAttribute('src'); media.load(); }
      blobs.forEach(u => URL.revokeObjectURL(u));
      gone = true;
      if (shown) shown.destroy();
      parts.done();
    },
  };
}

const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });
function nameCmp(a, b) { return collator.compare(a, b); }
