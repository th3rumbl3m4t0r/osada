/* The editors: text and markdown, the edit page, the sheet page, "edit as .ods". Part edit (util.js): loaded when the page opens, it
   uses the app's helpers (app.js, util.js) as globals. */
'use strict';

part('edit', () => {

/* ---- text encodings: UTF-8, else a single-byte legacy one, kept on save ---- */
const LEGACY = ['windows-1250', 'windows-1252', 'windows-1251', 'iso-8859-2', 'iso-8859-15', 'ibm852', 'koi8-r', 'macintosh'];
function guessLegacy() {
  const l = (navigator.language || '').slice(0, 2).toLowerCase();
  if (['cs', 'sk', 'pl', 'hu', 'sl', 'hr', 'ro', 'bs'].includes(l)) return 'windows-1250';
  if (['ru', 'uk', 'bg', 'be', 'mk', 'sr'].includes(l)) return 'windows-1251';
  return 'windows-1252';
}
function decodeBytes(bytes, enc) {
  if (!enc) {
    try { return { text: new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes), enc: 'utf-8' }; } catch (e) { enc = guessLegacy(); }
  }
  return { text: new TextDecoder(enc, { ignoreBOM: true }).decode(bytes), enc };
}
const encMaps = {};
function encodeText(s, enc) {
  if (enc === 'utf-8') return { bytes: new TextEncoder().encode(s), lost: 0 };
  let m = encMaps[enc];
  if (!m) {
    const d = new TextDecoder(enc);
    m = encMaps[enc] = new Map();
    for (let b = 255; b >= 0; b--) { const c = d.decode(new Uint8Array([b])); if (c.length === 1 && c !== '�') m.set(c, b); }
  }
  const out = [];
  let lost = 0;
  for (const ch of s) {
    const b = m.get(ch);
    if (b === undefined) { out.push(63); lost++; } else out.push(b);
  }
  return { bytes: new Uint8Array(out), lost };
}

/* for the editors: the whole file as it is now, never a copy from the browser's
   cache (which Chromium can piece together from an older, shorter range);
   anything but a full 200 would be saved back cut short */
async function fetchBytes(url, max, headers) {
  const r = await fetch(url, { credentials: 'same-origin', cache: 'no-store', headers: headers || {} });
  if (!r.ok) {
    if (r.status === 401 && window.onUnauthorized) window.onUnauthorized();
    throw new Error(r.status + ' ' + r.statusText);
  }
  if (r.status !== 200) throw new Error(tx('the file came back incomplete ({status}); open it again', { status: r.status }));
  const b = new Uint8Array(await r.arrayBuffer());
  if (b.length > max) throw new Error(tx('too big to edit here (over {size})', { size: fmtSize(max) }));
  return { bytes: b, etag: r.headers.get('etag') };
}

/* ---- text / markdown editor ---- */
function taReplace(ta, from, to, text, s0, s1) {
  ta.focus();
  ta.setSelectionRange(from, to);
  if (!document.execCommand('insertText', false, text)) {   // keeps the browser's undo; the fallback does not
    ta.setRangeText(text, from, to, 'end');
    ta.dispatchEvent(new Event('input'));
  }
  ta.setSelectionRange(s0, s1);
}
function lineRange(ta) {
  const v = ta.value;
  const s = v.lastIndexOf('\n', ta.selectionStart - 1) + 1;
  let endAt = ta.selectionEnd;
  if (endAt > ta.selectionStart && v[endAt - 1] === '\n') endAt--;   // whole lines selected: not the next one
  let e = v.indexOf('\n', endAt);
  if (e < 0) e = v.length;
  return [s, e];
}
function mdWrap(ta, a, b, ph) {
  const s = ta.selectionStart, e = ta.selectionEnd, v = ta.value;
  if (v.slice(s - a.length, s) === a && v.slice(e, e + b.length) === b) {   // already wrapped: unwrap
    taReplace(ta, s - a.length, e + b.length, v.slice(s, e), s - a.length, e - a.length);
    return;
  }
  const t = v.slice(s, e) || ph;
  taReplace(ta, s, e, a + t + b, s + a.length, s + a.length + t.length);
}
function mdLines(ta, prefix, strip, numbered) {
  const [s, e] = lineRange(ta);
  const lines = ta.value.slice(s, e).split('\n');
  const all = !numbered && lines.every(l => l.startsWith(prefix));
  const out = lines.map((l, i) => all ? l.slice(prefix.length)
    : (numbered ? (i + 1) + '. ' : prefix) + (strip ? l.replace(strip, '') : l)).join('\n');
  taReplace(ta, s, e, out, s, s + out.length);
}
function mdInsert(ta, text) {
  const s = ta.selectionStart, e = ta.selectionEnd;
  taReplace(ta, s, e, text, s + text.length, s + text.length);
}
const LIST_RE = /^([-*+]|\d+\.)\s+(\[[ xX]\]\s+)?/;
const MD_TOOLS = [
  ['b', 'bold (ctrl+b)', ta => mdWrap(ta, '**', '**', tx('bold'))],
  ['i', 'italic (ctrl+i)', ta => mdWrap(ta, '*', '*', tx('italic'))],
  ['s', 'strike through', ta => mdWrap(ta, '~~', '~~', tx('text'))],
  ['code', 'code', ta => (ta.value.slice(ta.selectionStart, ta.selectionEnd).includes('\n') ? mdWrap(ta, '```\n', '\n```', tx('code')) : mdWrap(ta, '`', '`', tx('code')))],
  null,
  ['h1', 'heading 1', ta => mdLines(ta, '# ', /^#{1,6}\s+/)],
  ['h2', 'heading 2', ta => mdLines(ta, '## ', /^#{1,6}\s+/)],
  ['h3', 'heading 3', ta => mdLines(ta, '### ', /^#{1,6}\s+/)],
  ['quote', 'quote', ta => mdLines(ta, '> ')],
  null,
  ['• list', 'bullet list', ta => mdLines(ta, '- ', LIST_RE)],
  ['1. list', 'numbered list', ta => mdLines(ta, '', LIST_RE, true)],
  ['[ ] task', 'task list', ta => mdLines(ta, '- [ ] ', LIST_RE)],
  null,
  ['link', 'link (ctrl+k)', ta => mdWrap(ta, '[', '](https://)', tx('text'))],
  ['reference', 'reference to a wiki article (ctrl+e): find one, or name one yet to be written', (ta, ed) => ed.reference().catch(fail)],
  ['image', 'image: a relative path shows a file from this folder', ta => mdWrap(ta, '![', '](picture.png)', tx('description'))],
  ['table', 'table', ta => mdInsert(ta, '\n| column | column |\n| ------ | ------ |\n| cell   | cell   |\n')],
  ['rule', 'horizontal rule', ta => mdInsert(ta, '\n---\n')],
];

/* Round 33: osada's toolbar (officebar.js) over text and markdown: LibreOffice's commands as
   markdown's marks; plain text has undo and redo */
const MD_CMDS = ['.uno:Undo', '.uno:Redo', '.uno:StyleApply', '.uno:Bold', '.uno:Italic', '.uno:Strikeout', '.uno:DefaultBullet',
  '.uno:DefaultNumbering', '.uno:InsertTable', '.uno:HyperlinkDialog'];
const MD_STYLES = [['Default Paragraph Style', ''], ['Heading 1', '# '], ['Heading 2', '## '], ['Heading 3', '### '], ['Block Quotation', '> '], ['Preformatted Text', '```']];
// the line's heading or quote mark, as another or none
function mdBlock(ta, prefix) {
  const [s, e] = lineRange(ta);
  const out = ta.value.slice(s, e).split('\n').map(l => prefix + l.replace(/^(#{1,6}\s+|>\s?)/, '')).join('\n');
  taReplace(ta, s, e, out, s, s + out.length);
}

class TextEditor {
  constructor(host, text, opts) {
    this.opts = opts;
    this.md = !!opts.md;
    this.eol = text.includes('\r\n') ? '\r\n' : '\n';
    text = text.replace(/\r\n/g, '\n');
    this.ta = h('textarea', { class: 'src', spellcheck: this.md, autocapitalize: 'off' });
    this.ta.value = text;
    this.saved = this.ta.value;
    this.wasDirty = false;
    this.ta.addEventListener('input', () => { this.changed(); if (this.md) this.preview(); });
    // an input method composing: the text is not to be changed under it
    this.composing = false;
    this.ta.addEventListener('compositionstart', () => { this.composing = true; });
    this.ta.addEventListener('compositionend', () => { this.composing = false; });
    this.ta.addEventListener('keydown', e => this.keys(e));
    const st = () => { cancelAnimationFrame(this.raf); this.raf = requestAnimationFrame(() => { this.status(); this.marks(); }); };
    this.ta.addEventListener('keyup', st);
    this.ta.addEventListener('click', st);
    const wrapOn = localStorage.getItem('osada.wrap') !== '0';
    this.ta.classList.toggle('nowrap', !wrapOn);
    const wrapBox = h('input', { type: 'checkbox', checked: wrapOn });
    wrapBox.addEventListener('change', () => { this.ta.classList.toggle('nowrap', !wrapBox.checked); localStorage.setItem('osada.wrap', wrapBox.checked ? '1' : '0'); });
    const tools = [];
    if (this.md) {
      for (const t of MD_TOOLS) {
        if (!t) { tools.push(h('span', { class: 'sep' })); continue; }
        const b = h('button', { text: tx(t[0]), title: tx(t[1]) });
        b.addEventListener('mousedown', e => e.preventDefault());
        b.addEventListener('click', () => t[2](this.ta, this));
        tools.push(b);
      }
      this.mode = localStorage.getItem('osada.mdmode') || (innerWidth > 900 ? 'split' : 'edit');
      this.modeBtns = ['edit', 'split', 'preview'].map(m => { const b = btn(tx(m), null, () => this.setMode(m)); b.dataset.mode = m; return b; });
      tools.push(h('span', { class: 'spacer' }), h('span', { class: 'seg' }, this.modeBtns));
    } else tools.push(h('span', { class: 'spacer' }));
    tools.push(h('label', { class: 'chk', title: tx('wrap long lines') }, wrapBox, ' ' + tx('wrap')));
    this.prev = h('div', { class: 'md-body md-preview' });
    this.split = h('div', { class: 'md-split' }, this.ta, this.md ? this.prev : null);
    this.ta.addEventListener('scroll', () => {
      if (!this.md || this.mode !== 'split') return;
      const r = this.ta.scrollTop / Math.max(1, this.ta.scrollHeight - this.ta.clientHeight);
      this.prev.scrollTop = r * (this.prev.scrollHeight - this.prev.clientHeight);
    });
    if (opts.office) {
      // Round 33: osada's toolbar, as over LibreOffice's documents; LibreOffice's page for the text
      const barHost = h('div', {});
      this.bar = new opts.office.OfficeBar(barHost, {
        kind: 'text', only: this.md ? MD_CMDS : ['.uno:Undo', '.uno:Redo'], acts: this.md ? ['picture'] : [],
        extra: (this.md ? [[{ act: 'code', i: 'code', t: 'code' }, { act: 'task', i: 'task', t: 'task list' }, { act: 'rule', i: 'rule', t: 'horizontal rule' },
          { act: 'ref', i: 'ref', t: 'reference to a wiki article (ctrl+e): find one, or name one yet to be written' }],
        [{ act: 'mode-edit', i: 'edit', t: 'edit', on: 1, ro: 1 }, { act: 'mode-split', i: 'split', t: 'split', on: 1, ro: 1 }, { act: 'mode-preview', i: 'preview', t: 'preview', on: 1, ro: 1 }]] : [])
          .concat([[{ act: 'wrap', i: 'wrap', t: 'wrap long lines', on: 1, ro: 1 }]]),
        run: (c, args) => this.command(c, args),
        act: a => this.act(a, wrapBox),
        focus: () => this.focus(),
      });
      if (this.md) this.bar.styles(MD_STYLES.map(([display]) => ({ display })));
      this.bar.press('wrap', wrapOn);
      this.split.classList.add('office', this.md ? 'md' : 'txt');
      clear(host).append(barHost, this.split);
    } else clear(host).append(h('div', { class: 'toolbar' }, tools), this.split);
    if (this.md) { this.setMode(this.mode); this.preview(true); }
  }

  /* a command of osada's toolbar (LibreOffice's name), as markdown */
  command(c, args) {
    const ta = this.ta, arg = n => { const a = (args || []).find(x => x[0] === n); return a ? a[1] : undefined; };
    ta.focus();
    if (c === '.uno:Undo' || c === '.uno:Redo') { document.execCommand(c === '.uno:Undo' ? 'undo' : 'redo'); return; }
    if (c === '.uno:Bold') mdWrap(ta, '**', '**', tx('bold'));
    else if (c === '.uno:Italic') mdWrap(ta, '*', '*', tx('italic'));
    else if (c === '.uno:Strikeout') mdWrap(ta, '~~', '~~', tx('text'));
    else if (c === '.uno:DefaultBullet') mdLines(ta, '- ', LIST_RE);
    else if (c === '.uno:DefaultNumbering') mdLines(ta, '', LIST_RE, true);
    else if (c === '.uno:InsertTable') mdInsert(ta, '\n| column | column |\n| ------ | ------ |\n| cell   | cell   |\n');
    else if (c === '.uno:HyperlinkDialog') mdWrap(ta, '[', '](https://)', tx('text'));
    else if (c === '.uno:StyleApply') {
      const st = MD_STYLES.find(x => x[0] === arg('Style'));
      if (!st) return;
      if (st[1] === '```') mdWrap(ta, '```\n', '\n```', tx('code'));
      else mdBlock(ta, st[1]);
    }
    this.marks();
  }
  act(a, wrapBox) {
    const ta = this.ta;
    if (a === 'picture') mdWrap(ta, '![', '](picture.png)', tx('description'));
    else if (a === 'code') MD_TOOLS[3][2](ta);
    else if (a === 'task') mdLines(ta, '- [ ] ', LIST_RE);
    else if (a === 'rule') mdInsert(ta, '\n---\n');
    else if (a === 'ref') this.reference().catch(fail);
    else if (a.startsWith('mode-')) this.setMode(a.slice(5));
    else if (a === 'wrap') { wrapBox.checked = !wrapBox.checked; wrapBox.dispatchEvent(new Event('change')); this.bar.press('wrap', wrapBox.checked); }
  }
  /* the line's style on osada's toolbar: a heading, a quote, or none */
  marks() {
    if (!this.bar || !this.md) return;
    const v = this.ta.value, p = this.ta.selectionStart, line = v.slice(v.lastIndexOf('\n', p - 1) + 1, p + 8);
    const m = /^(#{1,3}) |^> ?/.exec(line), st = m ? (m[1] ? MD_STYLES[m[1].length] : MD_STYLES[4]) : MD_STYLES[0];
    this.bar.set('.uno:StyleApply', true, { StyleName: st[0] });
  }

  setMode(m) {
    this.mode = m;
    localStorage.setItem('osada.mdmode', m);
    this.split.className = 'md-split mode-' + m + (this.bar ? ' office md' : '');
    if (this.modeBtns) this.modeBtns.forEach(b => b.classList.toggle('on', b.dataset.mode === m));
    if (this.bar) for (const x of ['edit', 'split', 'preview']) this.bar.press('mode-' + x, x === m);
    if (m !== 'preview') this.ta.focus();
  }

  preview(now) {
    clearTimeout(this.pt);
    this.pt = setTimeout(async () => {
      try {
        const r = await api('POST', '/api/md', { text: this.ta.value, img_base: this.opts.imgBase, link_base: this.opts.linkBase });
        this.prev.innerHTML = r.html;
      } catch (e) { /* keep the last preview */ }
    }, now ? 0 : 250);
  }

  keys(e) {
    const ta = this.ta, mod = e.ctrlKey || e.metaKey;
    if (this.md && mod && !e.altKey) {
      const k = e.key.toLowerCase();
      if (k === 'b') { e.preventDefault(); mdWrap(ta, '**', '**', tx('bold')); return; }
      if (k === 'i') { e.preventDefault(); mdWrap(ta, '*', '*', tx('italic')); return; }
      if (k === 'k') { e.preventDefault(); mdWrap(ta, '[', '](https://)', tx('text')); return; }
      if (k === 'e') { e.preventDefault(); this.reference().catch(fail); return; }
    }
    if (e.key === 'Tab' && !mod && !e.altKey) {
      e.preventDefault();
      const ind = this.md ? '  ' : '\t';
      const multi = ta.value.slice(ta.selectionStart, ta.selectionEnd).includes('\n');
      if (e.shiftKey || multi) {
        const [s, en] = lineRange(ta);
        const out = ta.value.slice(s, en).split('\n').map(l => (e.shiftKey ? l.replace(this.md ? /^ {1,2}/ : /^\t/, '') : ind + l)).join('\n');
        taReplace(ta, s, en, out, s, s + out.length);
      } else mdInsert(ta, ind);
      return;
    }
    // markdown lists go on with Enter; Enter on an empty item ends the list
    if (this.md && e.key === 'Enter' && !e.shiftKey && !mod && !e.altKey && ta.selectionStart === ta.selectionEnd) {
      const v = ta.value, p = ta.selectionStart, ls = v.lastIndexOf('\n', p - 1) + 1, line = v.slice(ls, p);
      const m = /^(\s*)([-*+] \[[ xX]\] |[-*+] |(\d+)([.)]) |> )/.exec(line);
      if (!m) return;
      e.preventDefault();
      if (line.length === m[0].length) { taReplace(ta, ls, p, '', ls, ls); return; }
      let mk = m[2];
      if (m[3]) mk = (+m[3] + 1) + m[4] + ' ';
      else mk = mk.replace(/\[[xX]\]/, '[ ]');
      const ins = '\n' + m[1] + mk;
      taReplace(ta, p, p, ins, p + ins.length, p + ins.length);
    }
  }

  /* the selection becomes a reference to a wiki article picked in wiki.js; in the wiki
     itself by its address alone (opts.refBase ''), elsewhere as /wiki/<address> */
  async reference() {
    const ta = this.ta, s = ta.selectionStart, e = ta.selectionEnd, sel = ta.value.slice(s, e).trim();
    const r = await withPart('wiki', x => x.refPicker(sel));
    if (!r) { ta.focus(); return; }
    const md = '[' + (sel || r.title).replace(/[[\]]/g, '') + '](' + (this.opts.refBase !== undefined ? this.opts.refBase : '/wiki/') + r.id + ')';
    taReplace(ta, s, e, md, s + md.length, s + md.length);
  }

  get dirty() { return this.ta.value !== this.saved; }
  get busy() { return this.composing; }
  changed() {
    const d = this.dirty;
    if (d !== this.wasDirty) { this.wasDirty = d; this.opts.onChange(d); }
  }
  markSaved(text) { this.saved = text; this.changed(); }
  /* someone else saved: their text, with the changes made here on top (by line; inside lines
     both changed, by character: where both changed the same characters, these) */
  rebase(theirs) {
    const ta = this.ta, mine = ta.value, r = mergeText(this.saved, mine, theirs);
    this.saved = theirs;
    if (r.text !== mine) {
      const s0 = r.place(ta.selectionStart), s1 = r.place(ta.selectionEnd), top = ta.scrollTop, left = ta.scrollLeft;
      // only the stretch that differs, so the rest stays as it is
      let a = 0, e1 = mine.length, e2 = r.text.length;
      while (a < e1 && a < e2 && mine.charCodeAt(a) === r.text.charCodeAt(a)) a++;
      while (e1 > a && e2 > a && mine.charCodeAt(e1 - 1) === r.text.charCodeAt(e2 - 1)) { e1--; e2--; }
      ta.setRangeText(r.text.slice(a, e2), a, e1, 'preserve');
      ta.setSelectionRange(s0, s1);
      ta.scrollTop = top;
      ta.scrollLeft = left;
      if (this.md) this.preview();
    }
    this.changed();
  }
  text() { return this.eol === '\n' ? this.ta.value : this.ta.value.replace(/\n/g, '\r\n'); }
  status() {
    const v = this.ta.value, p = this.ta.selectionStart;
    let line = 1;
    for (let i = v.indexOf('\n'); i >= 0 && i < p; i = v.indexOf('\n', i + 1)) line++;
    const col = p - v.lastIndexOf('\n', p - 1);
    this.opts.onStatus(tx('line {line}, col {col}', { line, col }) + ' | ' + txn(v.length, '{n} char', '{n} chars') + (this.eol === '\r\n' ? ' | crlf' : ''));
  }
  focus() { if (!this.md || this.mode !== 'preview') this.ta.focus(); }
  destroy() { clearTimeout(this.pt); if (this.bar) this.bar.destroy(); }
}

/* ---- merging text: by line (util.js merge3); lines both sides changed, by character ---- */
function mergeText(base, mine, theirs) {
  const B = base.split('\n'), M = mine.split('\n'), T = theirs.split('\n');
  const r = merge3({ items: B, keys: B }, { items: M, keys: M }, { items: T, keys: T }, (b, m, t) => {
    const bs = b.join('\n'), ms = m.join('\n'), ts = t.join('\n');
    if (ms === ts) return m;
    const cb = bs.split(''), cm = ms.split(''), ct = ts.split('');
    return merge3({ items: cb, keys: cb }, { items: cm, keys: cm }, { items: ct, keys: ct }).out.join('').split('\n');
  });
  const out = r.out, starts = [0];
  for (let i = 0; i + 1 < out.length; i++) starts.push(starts[i] + out[i].length + 1);
  const mstarts = [0];
  for (let i = 0; i + 1 < M.length; i++) mstarts.push(mstarts[i] + M[i].length + 1);
  /* an offset in mine to the same place in the result: the same column of the line it went to */
  const place = p => {
    let lo = 0, hi = M.length - 1;
    while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (mstarts[mid] <= p) lo = mid; else hi = mid - 1; }
    const l = Math.min(r.at[lo] === undefined ? out.length - 1 : r.at[lo], out.length - 1);
    return starts[l] + Math.min(p - mstarts[lo], out[l].length);
  };
  return { text: out.join('\n'), clashes: r.clashes, place };
}

/* ---- saving by itself, every editor: every few seconds what changed goes to the file (If-Match);
   when someone else saved meanwhile, their file comes in with the changes made here on top (by
   line, row, paragraph or slide; where both changed the same place, the change made here wins);
   with nothing to save, a change made elsewhere comes in by itself. The same for two people
   with it open at once: each one's changes reach the other within a few seconds. ---- */
const TICK = 5000;

/* io = {max: the file's size limit, dirty(), busy() (not now: a cell or an input method being
   typed in), flush() (before leaving: what is being typed goes in), pack() -> {bytes, done()}
   (or null: not saving, see held), rebase(bytes) (async: their file, the changes made here on
   top), who(list) (Round 33: who has it open)}; show() repaints the titlebar's mark */
function autosave(loc, path, etag, io, show) {
  let saving = false, job = Promise.resolve(), failed = '', running = false, told = 0, stopped = false;
  /* the editing in the files log (Round 27): one line when it opens, one when it closes, the saves
     between counted there (x-edit-id), not a line each */
  const edit = { id: null };
  const lv = window.osadaLive || null;
  const who = r => { if (r && r.who && io.who) io.who(r.who); };
  const opened = () => api('POST', '/api/edit/open', { loc, path, conn: lv ? lv.conn : null }).then(r => { if (!stopped) { edit.id = r.id; who(r); } }).catch(() => {});
  opened();
  const mine = () => (edit.id ? { 'x-edit-id': edit.id } : {});
  const closed = () => {
    if (!edit.id) return;
    const id = edit.id;
    edit.id = null;
    // as the page goes away a beacon is what still gets out (a fetch with keepalive where there is none)
    const body = JSON.stringify({ id });
    // both: whichever gets there closes it (the other finds it closed)
    if (navigator.sendBeacon) navigator.sendBeacon('/api/edit/close', new Blob([body], { type: 'text/plain' }));
    fetch('/api/edit/close', { method: 'POST', keepalive: true, credentials: 'same-origin', headers: { 'x-shelf': '1', 'content-type': 'text/plain' }, body }).catch(() => {});
  };
  // still here, and who else is: every 15 s, or with the live stream (Round 31) every minute, as the list comes down it
  let aliveAt = 0;
  const ping = more => {
    if (!edit.id) return;
    aliveAt = Date.now();
    api('POST', '/api/edit/alive', { id: edit.id, ...(more || {}) }).then(r => { if (r && r.known === false && !stopped) { edit.id = null; opened(); } else who(r); }).catch(() => {});
  };
  const alive = setInterval(() => { if (!(lv && lv.conn) || Date.now() - aliveAt > 55000) ping(); }, 15000);
  /* Round 33: the live stream: who is in the file, and a save made elsewhere looked at at once */
  let conn = null, soon = null;
  const unLive = lv ? lv.on(m => {
    if (!m || stopped) return;
    if (!m.event) { if ('conn' in m) { const was = conn; conn = m.conn || null; if (conn && conn !== was) ping({ conn }); } return; }
    const d = m.data || {};
    if (!edit.id || d.edit !== edit.id) return;
    if (m.event === 'who' && io.who) io.who(d.who);
    else if (m.event === 'saved' && d.etag && d.etag !== etag) { clearTimeout(soon); soon = setTimeout(() => { if (!running) { running = true; run(tick).then(() => { running = false; }); } }, 300); }
  }) : null;
  const back = e => { if (e.persisted && !stopped && !edit.id) opened(); };
  window.addEventListener('pagehide', closed);
  window.addEventListener('pageshow', back);
  // one thing at a time; the same error again is not shown again
  const run = f => (job = job.then(f).then(() => { failed = ''; }, e => { if (e.message !== failed) fail(e); failed = e.message; }));
  // with two people at it the file comes in every few seconds: say so once a minute at most
  const note = msg => { if (Date.now() - told > 60000) { told = Date.now(); toast(msg, 'warn'); } };
  async function reload(msg) {
    const cur = await fetchBytes(U.raw(loc, path), io.max, mine());
    await io.rebase(cur.bytes);
    etag = cur.etag;
    note(msg);
  }
  async function save() {
    for (let tries = 0; io.dirty(); tries++) {
      const p = await io.pack();
      if (!p) return;
      saving = true;
      show();
      try {
        etag = (await putRaw(U.raw(loc, path), p.bytes, { 'if-match': etag, ...mine() })).etag;
        p.done();
        return;
      } catch (e) {
        if (e.status !== 412 || tries >= 2) throw e;
      } finally {
        saving = false;
        show();
      }
      await reload(tx('changed elsewhere meanwhile: your edits went on top of that version'));
    }
  }
  async function tick() {
    if (io.busy()) return;
    if (io.dirty()) return save();
    if (document.hidden) return;
    const l = await api('GET', U.ls(loc, path));
    if (l.file && l.file.etag !== etag && !io.busy() && !io.dirty()) await reload(tx('changed elsewhere: reloaded'));
  }
  const timer = setInterval(() => { if (running) return; running = true; run(tick).then(() => { running = false; }); }, TICK);
  const now = () => { if (io.flush) io.flush(); return run(save); };
  const vis = () => { if (document.hidden) now(); };
  document.addEventListener('visibilitychange', vis);
  return {
    get saving() { return saving; },
    save: now,
    leave: url => now().then(() => navigate(url)),
    stop: () => {
      stopped = true;
      clearInterval(timer); clearInterval(alive); clearTimeout(soon); if (unLive) unLive(); document.removeEventListener('visibilitychange', vis);
      window.removeEventListener('pagehide', closed); window.removeEventListener('pageshow', back);
      // what is still being saved goes first, then the editing closes
      job.then(closed, closed);
    },
  };
}

/* ---- the edit page: md / text / csv / rtf / odt / odp, saving by itself ---- */
async function editPage(loc, path, parts) {
  const ls = await api('GET', U.ls(loc, path));
  if (!ls.file) return { redirect: U.files(loc, path) };
  const name = ls.file.name, dir = parentPath(path);
  /* Round 28: documents, spreadsheets, presentations and drawings open in the office (its own page:
     LibreOffice needs a cross-origin isolated one); ?quick=1 keeps the quick editor */
  if (officeEdits(name) && new URLSearchParams(location.search).get('quick') !== '1') {
    location.replace(officeUrl(loc, path, ls.write, splitPath(path).length ? U.files(loc, dir) : '/shared', name));
    return { el: h('section', { class: 'win' }, h('div', { class: 'dlg-text dim', text: tx('opening the office…') })), title: name };
  }
  const kind = editorOf(name);
  if (!kind) return { redirect: U.view(loc, path) };
  if (!ls.write) return { redirect: U.view(loc, path) };
  if (kind === 'sheet') return sheetPage(loc, path, ls, parts);
  const max = kind === 'md' || kind === 'text' ? 8 << 20 : 32 << 20;
  let { bytes, etag } = await fetchBytes(U.raw(loc, path), max);
  // documents (rtf, odt) in the document editor (rich.js), presentations (odp) in the slide editor (slides.js), the rest as text
  const rich = kind === 'rtf' || kind === 'odt' || kind === 'odp';
  const x = rich || kind === 'csv' ? await parts.hold(kind) : {};
  /* Round 33: osada's toolbar over its own editors as over LibreOffice's, and LibreOffice's look
     inside: its page, Calc's grid, its fonts (from the office's engine) */
  const office = kind !== 'odp' ? await parts.hold('officebar') : null;
  if (office && S.me && S.me.office) office.engineFonts(S.me.office);
  const present = office ? presence() : null;
  const parse = b => (kind === 'odt' ? x.ODT.parse(b) : kind === 'rtf' ? x.RTF.parse(x.RTF.bytesToString(b)) : kind === 'odp' ? x.ODP.parse(b) : null);
  const doc = await parse(bytes);

  const host = h('div', { class: 'edit-host edit-' + kind });
  const mark = h('span', { class: 'dirty', text: '' });
  // saving is held back (it would drop something, or lose characters): this saves anyway
  const saveBtn = btn(tx('save'), tx('save (ctrl+s)'), () => { held = ''; lostOk = true; saver.save(); }, 'primary');
  saveBtn.hidden = true;
  const encSel = h('select', { title: tx('text encoding of the file') });
  const note = h('div', { class: 'note warn', hidden: true });
  let ed = null, enc = 'utf-8', bom = false, statusText = '', lostOk = false, held = '', saver = null;
  // what this copy and the file last agreed on: csv rows; documents' and slides' keys (and the bytes, for how they read back)
  let base = null;

  const show = () => {
    mark.textContent = saver && saver.saving ? tx('saving…') : held ? tx('not saved') : ed && ed.dirty ? '* ' + tx('modified') : '';
    saveBtn.hidden = !held;
  };
  const onChange = () => show();
  const onStatus = t => { statusText = t; setStatus((!rich ? enc + (bom ? ' bom' : '') + ' | ' : '') + t); };
  const text = b => { let t = decodeBytes(b, enc).text; if (t.startsWith('\uFEFF')) t = t.slice(1); return t; };

  function load(forceEnc) {
    if (ed && ed.destroy) ed.destroy();
    if (rich) {
      ed = kind === 'odp' ? new x.SlideEditor(host, doc, { onChange, format: x.ODP_FORMAT })
        : new x.DocEditor(host, doc, { onChange, office, format: kind === 'rtf' ? x.RTF_FORMAT : x.ODT_FORMAT });
      const lost = Object.keys(ed.lost);
      if (lost.length) { note.hidden = false; note.textContent = tx('this file has {what}: the editor does not keep them, saving drops them.', { what: lost.map(k => tx(k)).join(', ') }); }
      base = ed.snapshot();   // as opened: the editor's copy reads as the file does
      base.keysT = base.keys;
      onStatus(kind);
      return;
    }
    const d = decodeBytes(bytes, forceEnc);
    enc = d.enc;
    let t = d.text;
    bom = t.startsWith('\uFEFF');
    if (bom) t = t.slice(1);
    encSel.replaceChildren(...['utf-8'].concat(LEGACY).map(e => h('option', { value: e, text: e })));
    encSel.value = enc;
    if (kind === 'csv') {
      const colWidth = S.me && S.me.prefs ? S.me.prefs.csv_col_width : undefined;
      ed = new x.CsvGrid(host, t, { name, onChange, onStatus, office, colWidth, onColWidth: v => setPref('csv_col_width', v).catch(fail) });
      base = ed.snapshot();
    }
    else ed = new TextEditor(host, t, { md: kind === 'md', office, onChange, onStatus, imgBase: '/api/raw/' + loc + encP(dir) + '/', linkBase: '/view/' + loc + encP(dir) + '/' });
    if (ed.status) ed.status();
    show();
    if (!forceEnc && enc !== 'utf-8') toast(tx('not UTF-8: opened as {enc}, pick another encoding if it looks wrong', { enc }), 'warn');
  }
  encSel.addEventListener('change', async () => {
    if (ed.dirty && !(await confirmBox(tx('encoding'), tx('reload the file as {enc}? the changes are lost.', { enc: encSel.value }), tx('reload'), true))) { encSel.value = enc; return; }
    lostOk = false;
    held = '';
    load(encSel.value);
  });

  /* what goes to the file now, and what to note once it is stored */
  async function pack() {
    if (held) return null;
    if (rich) {
      const lost = Object.keys(ed.lost);
      if (lost.length && !lostOk) {
        if (!(await confirmBox(tx('save'), tx('saving drops the {what} in this file. save anyway?', { what: lost.map(k => tx(k)).join(', ') }), tx('save'), true))) { held = 'lost'; show(); return null; }
        lostOk = true;
      }
      // the copy and the file it makes, at the same moment (typing may go on meanwhile)
      const rev = ed.rev, snap = ed.snapshot(), made = await ed.file(snap);
      const out = typeof made === 'string' ? new TextEncoder().encode(made) : made;   // rtf is text (ASCII)
      return { bytes: out, done: () => { base = Object.assign(snap, { bytes: out }); if (ed.rev === rev) ed.markSaved(); } };
    }
    const snap = kind === 'csv' ? ed.snapshot() : ed.ta.value, depth = kind === 'csv' ? ed.undos.length : 0;
    const r = encodeText((bom ? '\uFEFF' : '') + ed.text(), enc);
    if (r.lost && !lostOk) {
      if (!(await confirmBox(tx('encoding'), tx('{n} characters cannot be stored in {enc} and would become "?". save anyway? (or switch the encoding to utf-8)', { n: r.lost, enc }), tx('save'), true))) { held = 'enc'; show(); return null; }
      lostOk = true;
    }
    return { bytes: r.bytes, done: () => { if (kind === 'csv') { base = snap; ed.storedAt(depth); } else ed.markSaved(snap); } };
  }

  /* someone else saved: their file, with the changes made here on top */
  async function rebase(b) {
    if (kind === 'csv') { base = ed.rebase(text(b), base); return; }
    if (!rich) { ed.rebase(text(b).replace(/\r\n/g, '\n')); return; }
    const theirs = await parse(b);
    if (!base.keysT && base.bytes) base.read = await parse(base.bytes);   // how what was saved reads back, for comparing with theirs
    base = ed.rebase(theirs, base);
  }

  load();
  saver = autosave(loc, path, etag, {
    max,
    dirty: () => !!(ed && ed.dirty) && !held,
    busy: () => !!(ed && ed.busy),
    flush: () => { if (ed.flush) ed.flush(); },
    pack, rebase,
    who: present ? present.set : null,
  }, show);
  bytes = null;

  /* a copy as docx: downloaded, or saved next to it */
  async function exportDocx() {
    const to = stem(name) + '.docx';
    const how = await dialog({
      title: tx('export as docx'), body: h('div', { class: 'dlg-text', text: tx('a copy of {name} as it is now, in the Word format.', { name }) }),
      buttons: [{ label: tx('cancel'), value: null }, { label: tx('save as {name}', { name: to }), value: 'save' }, { label: tx('download'), value: 'dl', primary: true }],
    });
    if (!how) return;
    const out = await withPart('docx', ({ DOCX, Rich }) => DOCX.write(Rich.flat(ed.page), { font: ed.font, size: ed.size }));
    await keepCopy(how, loc, dir, to, out, 'application/vnd.openxmlformats-officedocument.wordprocessingml.document');
  }

  /* a copy as pptx: downloaded, or saved next to it */
  async function exportPptx() {
    const to = stem(name) + '.pptx';
    const how = await dialog({
      title: tx('export as pptx'), body: h('div', { class: 'dlg-text', text: tx('a copy of {name} as it is now, in the PowerPoint format.', { name }) }),
      buttons: [{ label: tx('cancel'), value: null }, { label: tx('save as {name}', { name: to }), value: 'save' }, { label: tx('download'), value: 'dl', primary: true }],
    });
    if (!how) return;
    const out = await withPart('pptx', ({ PPTX }) => PPTX.write(ed.deck()));
    await keepCopy(how, loc, dir, to, out, 'application/vnd.openxmlformats-officedocument.presentationml.presentation');
  }

  const el = h('section', { class: 'win editwin' },
    h('div', { class: 'titlebar' }, h('span', { class: 'grip', text: '::' }), crumbs(loc, ls.root_name, path, false), mark, present ? present.el : null,
      h('span', { class: 'spacer' }), h('span', { class: 'dim', text: tx('saves by itself') }), saveBtn,
      kind === 'odp' ? btn(tx('export .pptx'), tx('a copy in the PowerPoint format'), () => exportPptx().catch(fail))
        : rich ? btn(tx('export .docx'), tx('a copy in the Word format'), () => exportDocx().catch(fail)) : encSel,
      btn(tx('view'), tx('view'), () => saver.leave(U.view(loc, path))),
      btn(tx('close'), tx('back to the folder'), () => saver.leave(splitPath(path).length ? U.files(loc, dir) : '/shared'))),
    note, host);
  return {
    el, cls: 'fill', title: name,
    status: '',
    autosaves: true,
    dirty: () => !!(ed && ed.dirty) || !!(saver && saver.saving),
    save: () => { if (held) { held = ''; lostOk = true; } return saver.save(); },
    destroy: () => { saver.stop(); if (ed && ed.destroy) ed.destroy(); },
    shown: () => { onStatus(statusText); if (ed.focus) ed.focus(); else (ed.page || ed.scroll).focus(); },
  };
}

/* who has it open (Round 33, as the office's page shows it): with someone else, the number of
   people; your own other tabs count, so it shows when you have it open twice; the list on hover */
function presence() {
  const NS = 'http://www.w3.org/2000/svg', svg = document.createElementNS(NS, 'svg');
  svg.setAttribute('viewBox', '0 0 16 16');
  svg.setAttribute('aria-hidden', 'true');
  for (const [t, a] of [['circle', { cx: 5.5, cy: 5, r: 2.6 }], ['path', { d: 'M0.5 14c0-3 2.2-5 5-5s5 2 5 5z' }], ['circle', { cx: 11.5, cy: 5.5, r: 2.2 }],
    ['path', { d: 'M11.2 9.2c2.5 0 4.3 1.8 4.3 4.8h-3.6c0-1.9-0.3-3.5-1.4-4.7z' }]]) {
    const n = document.createElementNS(NS, t);
    for (const [k, v] of Object.entries(a)) n.setAttribute(k, v);
    svg.appendChild(n);
  }
  const n = h('span', { text: '' }), list = h('div', { class: 'body' });
  const el = h('span', { class: 'present', tabindex: '0', hidden: true }, svg, n, h('div', { class: 'win present-list' }, h('div', { class: 'titlebar', text: tx('open now') }), list));
  const clock = ms => new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  const set = who => {
    const people = Array.isArray(who) ? who : [];
    if (window.editTest) window.editTest.who = people;
    const tabs = people.reduce((k, w) => k + (w.windows || 1), 0);
    el.hidden = tabs < 2;
    if (el.hidden) return;
    n.textContent = people.length > 1 ? String(people.length) : '×' + tabs;
    const where = t => (t.place && t.place.text) || '';
    list.replaceChildren(...people.map(w => h('div', { class: 'who' },
      h('span', {}, h('b', { text: w.user }), w.me ? h('span', { class: 'dim', text: ' (' + tx('you') + ')' }) : null),
      h('span', { class: 'dim', text: tx(w.view ? 'looking since {t}' : 'editing since {t}', { t: clock(w.since) }) + (w.windows > 1 ? ', ' + txn(w.windows, '{n} window', '{n} windows') : '') }),
      ...(w.tabs || []).filter(t => where(t) || w.windows > 1).map(t => h('span', { class: 'tab' + (t.here ? ' here' : ''),
        text: (t.here ? tx('this tab') : w.me ? tx('another tab') : t.view ? tx('looking') : tx('editing')) + (where(t) ? ': ' + where(t) : '') })))));
    el.title = people.map(w => w.user + (w.me ? ' (' + tx('you') + ')' : '') + (w.windows > 1 ? ' ×' + w.windows : '')).join(', ');
  };
  return { el, set };
}

/* ---- the sheet page: ods, saving by itself the same way (merged by cell) ---- */
const SHEET_MAX = 32 << 20;
async function sheetPage(loc, path, ls, parts) {
  const name = ls.file.name, dir = parentPath(path);
  const { bytes, etag } = await fetchBytes(U.raw(loc, path), SHEET_MAX);
  const { SheetGrid } = await parts.hold('sheet');
  const host = h('div', { class: 'edit-host edit-sheet' });
  const mark = h('span', { class: 'dirty', text: '' });
  let grid = null, statusText = '', saver = null;

  const show = () => { mark.textContent = saver && saver.saving ? tx('saving…') : grid && grid.dirty ? '* ' + tx('modified') : ''; };
  const onStatus = t => { statusText = t; setStatus(t); };

  /* a copy as xlsx: downloaded, or saved next to it */
  async function exportXlsx() {
    const to = stem(name) + '.xlsx';
    const how = await dialog({
      title: tx('export as xlsx'), body: h('div', { class: 'dlg-text', text: tx('a copy of {name} as it is now, in the Excel format.', { name }) }),
      buttons: [{ label: tx('cancel'), value: null }, { label: tx('save as {name}', { name: to }), value: 'save' }, { label: tx('download'), value: 'dl', primary: true }],
    });
    if (!how) return;
    await keepCopy(how, loc, dir, to, await grid.xlsx(), 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet');
  }

  grid = await SheetGrid.open(host, bytes, { name, onChange: show, onStatus });
  saver = autosave(loc, path, etag, {
    max: SHEET_MAX,
    dirty: () => grid.dirty,
    busy: () => !!grid.edit,
    flush: () => { if (grid.edit) grid.commit(true); },
    pack: async () => { const out = await grid.pack(); return { bytes: out.bytes, done: () => grid.stored(out) }; },
    rebase: b => grid.rebase(b),
  }, show);

  const el = h('section', { class: 'win editwin' },
    h('div', { class: 'titlebar' }, h('span', { class: 'grip', text: '::' }), crumbs(loc, ls.root_name, path, false), mark,
      h('span', { class: 'spacer' }), h('span', { class: 'dim', text: tx('saves by itself') }),
      btn(tx('export .xlsx'), tx('a copy in the Excel format'), () => exportXlsx().catch(fail)),
      btn(tx('view'), tx('view'), () => saver.leave(U.view(loc, path))),
      btn(tx('close'), tx('back to the folder'), () => saver.leave(splitPath(path).length ? U.files(loc, dir) : '/shared'))),
    host);
  return {
    el, cls: 'fill', title: name,
    status: '',
    autosaves: true,
    dirty: () => grid.dirty || saver.saving,
    save: () => saver.save(),
    destroy: () => { saver.stop(); grid.destroy(); },
    shown: () => { onStatus(statusText); grid.scroll.focus(); },
  };
}


/* an export: downloaded (how 'dl'), or saved next to the file as `to` */
async function keepCopy(how, loc, dir, to, bytes, type) {
  if (how === 'dl') {
    const href = URL.createObjectURL(new Blob([bytes], { type }));
    const a = h('a', { href, download: to });
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(href), 60000);
    return;
  }
  const url = U.raw(loc, joinPath(dir, to));
  try {
    await putRaw(url + '?mode=new', bytes);
  } catch (e) {
    if (e.status !== 409) throw e;
    if (!(await confirmBox(tx('already there'), tx('{name} exists. replace it?', { name: to }), tx('replace'), true))) return;
    await putRaw(url, bytes);
  }
  toast(tx('saved {name}', { name: to }));
}

/* a docx or doc is shown, not edited: an .odt made from it is */
async function editAsOdt(loc, path, name) {
  const to = joinPath(parentPath(path), stem(name) + '.odt'), url = U.raw(loc, to);
  const { bytes } = await fetchBytes(U.raw(loc, path), 64 << 20);
  const [r, o] = await Promise.all([hold(docPart(name)), hold('odt')]);
  let doc, out;
  try {
    doc = await r.readDoc(bytes);
    out = await o.ODT.write(doc.blocks, { font: doc.font, size: doc.size });
  } finally {
    release(docPart(name));
    release('odt');
  }
  try {
    await putRaw(url + '?mode=new', out);
  } catch (e) {
    if (e.status !== 409) throw e;
    const v = await dialog({
      title: tx('already there'), body: h('div', { class: 'dlg-text', text: tx('{name} exists.', { name: stem(name) + '.odt' }) }),
      buttons: [{ label: tx('cancel'), value: null }, { label: tx('replace it'), value: 'replace', danger: true }, { label: tx('edit that one'), value: 'open', primary: true }],
    });
    if (!v) return;
    if (v === 'replace') await putRaw(url, out);
  }
  const lost = Object.keys(doc.lost || {});
  if (lost.length || doc.macros) toast(tx('not carried into the .odt: {what}', { what: lost.map(k => tx(k)).concat(doc.macros ? [tx('macros')] : []).join(', ') }), 'warn');
  navigate(U.edit(loc, to));
}

/* a pptx or ppt is shown, not edited: an .odp made from it is (what the masters draw becomes part of each slide) */
async function editAsOdp(loc, path, name) {
  const to = joinPath(parentPath(path), stem(name) + '.odp'), url = U.raw(loc, to);
  const { bytes } = await fetchBytes(U.raw(loc, path), 128 << 20);
  const [r, o] = await Promise.all([hold(slidesPart(name)), hold('odp')]);
  let deck, out;
  try {
    deck = await r.readDeck(bytes);
    out = await o.ODP.write(deck, { flatten: true });
  } finally {
    release(slidesPart(name));
    release('odp');
  }
  try {
    await putRaw(url + '?mode=new', out);
  } catch (e) {
    if (e.status !== 409) throw e;
    const v = await dialog({
      title: tx('already there'), body: h('div', { class: 'dlg-text', text: tx('{name} exists.', { name: stem(name) + '.odp' }) }),
      buttons: [{ label: tx('cancel'), value: null }, { label: tx('replace it'), value: 'replace', danger: true }, { label: tx('edit that one'), value: 'open', primary: true }],
    });
    if (!v) return;
    if (v === 'replace') await putRaw(url, out);
  }
  const lost = Object.keys(deck.lost || {});
  if (lost.length || deck.macros) toast(tx('not carried into the .odp: {what}', { what: lost.map(k => tx(k)).concat(deck.macros ? [tx('macros')] : []).join(', ') }), 'warn');
  navigate(U.edit(loc, to));
}

/* an xlsx is shown, not edited: an .ods made from it is */
async function editAsOds(loc, path, name) {
  const to = joinPath(parentPath(path), stem(name) + '.ods'), url = U.raw(loc, to);
  const { bytes } = await fetchBytes(U.raw(loc, path), SHEET_MAX);
  let macros = false;
  const out = await withPart(sheetPart(name), async ({ openBook, OdsOut, Calc }) => {
    const book = await openBook(bytes);
    macros = !!book.macros;
    return OdsOut.write(book, new Calc(book));
  });
  if (macros) toast(tx('the macros of {name} were left out', { name }), 'warn');
  try {
    await putRaw(url + '?mode=new', out);
  } catch (e) {
    if (e.status !== 409) throw e;
    const v = await dialog({
      title: tx('already there'), body: h('div', { class: 'dlg-text', text: tx('{name} exists.', { name: stem(name) + '.ods' }) }),
      buttons: [{ label: tx('cancel'), value: null }, { label: tx('replace it'), value: 'replace', danger: true }, { label: tx('edit that one'), value: 'open', primary: true }],
    });
    if (!v) return;
    if (v === 'replace') await putRaw(url, out);
  }
  navigate(U.edit(loc, to));
}

return { editPage, sheetPage, editAsOds, editAsOdt, editAsOdp, TextEditor, fetchBytes, decodeBytes, encodeText };
});
