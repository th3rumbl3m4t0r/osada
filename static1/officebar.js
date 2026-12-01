/* osada's toolbar for documents, spreadsheets, presentations and drawings (Round 33): the same bar
   goes around LibreOffice's document (web/zetaoffice, whose own menus and toolbars are hidden) and,
   next, around osada's own editors (rtf, csv, txt, md). Buttons with icons, the paragraph style,
   the font and its size, colours; each says what it does and shows the state its editor reports
   (set). Commands are LibreOffice's names (.uno:Bold): an editor of osada's maps those it has to
   its own, and a command an editor has not is not shown (set(c, false, null, true)).

   new OfficeBar(host, {kind: 'text'|'sheet'|'slides'|'draw', readOnly, run(command, args),
     act(name) for the page's own (picture, find, menus, comments), focus() back to the document,
     only: the commands an editor of osada's has (the rest not shown), acts: the page's own it has
     (default all), extra: groups of the editor's own after them ({act, i or s, t} or {node})})
   .commands(): the commands whose state the bar shows; .set(command, enabled, value, none);
   .fonts(list), .styles([{name, display}]); .press(name, on) for the page's toggles. */
(function () {
'use strict';

const tx = s => (typeof window.tx === 'function' ? window.tx(s) : s);
const NS = 'http://www.w3.org/2000/svg';

/* 16×16 line icons in currentColor, square ends as osada's corners */
const ICONS = {
  undo: 'M5.5 3 2.5 6l3 3M2.5 6H10a3.5 3.5 0 0 1 0 7H6',
  redo: 'M10.5 3l3 3-3 3M13.5 6H6a3.5 3.5 0 0 0 0 7h4',
  left: 'M2 3h12M2 6.5h8M2 10h12M2 13.5h8',
  center: 'M2 3h12M4 6.5h8M2 10h12M4 13.5h8',
  right: 'M2 3h12M6 6.5h8M2 10h12M6 13.5h8',
  justify: 'M2 3h12M2 6.5h12M2 10h12M2 13.5h12',
  top: 'M2 2.5h12M8 5v9M5 8l3-3 3 3',
  middle: 'M2 8h12M8 1.5v4M6 3.5l2 2 2-2M8 14.5v-4M6 12.5l2-2 2 2',
  bottom: 'M2 13.5h12M8 2v9M5 8l3 3 3-3',
  bullets: 'M6 4h8M6 8h8M6 12h8M2 4h1.5M2 8h1.5M2 12h1.5',
  numbers: 'M7 4h7M7 8h7M7 12h7M2.5 2.5h1v3M2 9h2l-2 3h2',
  outdent: 'M2 3h12M7 6.5h7M7 10h7M2 13.5h12M4.5 6 2 8.25l2.5 2.25',
  indent: 'M2 3h12M7 6.5h7M7 10h7M2 13.5h12M2 6l2.5 2.25L2 10.5',
  table: 'M2 3h12v10H2zM2 6.5h12M2 10h12M6 3v10M10 3v10',
  picture: 'M2 3h12v10H2zM2 11l3.5-3.5 3 3 2-2L14 12M10.5 5.5h1',
  link: 'M6.5 9.5l3-3M7 5l1.5-1.5a2.5 2.5 0 0 1 3.5 3.5L10.5 8.5M9 11l-1.5 1.5A2.5 2.5 0 0 1 4 9l1.5-1.5',
  comment: 'M2 3h12v8H7.5L4.5 14v-3H2z',
  pagebreak: 'M3 2v4h10V2M3 14v-4h10v4M1 8h2M5 8h2M9 8h2M13 8h2',
  find: 'M6.5 2.5a4 4 0 1 1 0 8 4 4 0 0 1 0-8zM9.5 9.5 14 14',
  menu: 'M2 4h12M2 8h12M2 12h12',
  side: 'M2 3h12v10H2zM10 3v10',
  wrap: 'M2 3h12M2 7.5h9a2.5 2.5 0 0 1 0 5H8.5M10 11l-1.5 1.5L10 14M2 12.5h3',
  merge: 'M2 3h12v10H2zM4.5 8h7M9.5 6l2 2-2 2M6.5 6l-2 2 2 2',
  rowAdd: 'M2 4h12M2 12h12M8 6v4M6 8h4',
  colAdd: 'M4 2v12M12 2v12M6 8h4M8 6v4',
  rowDel: 'M2 4h12M2 12h12M6 8h4',
  colDel: 'M4 2v12M12 2v12M6 8h4',
  sortUp: 'M4.5 13V3M2.5 5l2-2 2 2M9 4h5M9 8h3.5M9 12h2',
  sortDown: 'M4.5 3v10M2.5 11l2 2 2-2M9 4h2M9 8h3.5M9 12h5',
  filter: 'M2 3h12l-4.5 5v5l-3 1.5V8z',
  freeze: 'M2 3h12v10H2zM2 6.5h12M5.5 3v10',
  chart: 'M2 14h12M4 13V9M7 13V5M10 13V7M13 13V3',
  slideAdd: 'M2 4h10v7H2zM14 6v7H5M7 6v3M5.5 7.5h3',
  slideCopy: 'M2 2.5h9v6.5H2zM5 11.5h9V5',
  slideDel: 'M2 4h10v7H2zM5 7.5h4',
  textbox: 'M2 3h12v10H2zM5 6h6M8 6v5',
  rect: 'M2.5 4h11v8h-11z',
  ellipse: 'M8 3.5c3.3 0 5.5 2 5.5 4.5S11.3 12.5 8 12.5 2.5 10.5 2.5 8 4.7 3.5 8 3.5z',
  line: 'M3 13 13 3',
  present: 'M4.5 3v10l8.5-5z',
  clear: 'M3 3h8M7 3l-2 10M10 9l4 4M14 9l-4 4',
  hl: 'M4 10.5l6.5-6.5 2.5 2.5L6.5 13H4zM9 5.5l2.5 2.5',
  code: 'M5.5 4 2 8l3.5 4M10.5 4 14 8l-3.5 4',
  quote: 'M3 4v4h3v-4zM3 8c0 2-1 3-1.5 3.5M9 4v4h3v-4zM9 8c0 2-1 3-1.5 3.5',
  task: 'M2 3.5h3.5V7H2zM2.8 5.2l.9.9 1.6-1.6M8 5h6M2 10h3.5v3.5H2zM8 11.5h6',
  rule: 'M2 8h12M2 4.5h12M2 11.5h12',
  ref: 'M3 2.5h8.5v11H3zM5.5 2.5v11M7.5 5.5h2.5M7.5 8h2.5',
  edit: 'M10.5 2.5 13.5 5.5 6 13H3v-3zM9 4l3 3',
  split: 'M2 3h12v10H2zM8 3v10',
  preview: 'M1.5 8S4 3.5 8 3.5 14.5 8 14.5 8 12 12.5 8 12.5 1.5 8 1.5 8zM8 6a2 2 0 1 1 0 4 2 2 0 0 1 0-4z',
  header: 'M2 3h12v10H2zM2 6.5h12M3.5 4.75h9',
  wrapOff: 'M2 4h12M2 8h12M2 12h7',
  bg: 'M3.5 8 8 3.5 12.5 8 8 12.5zM13.5 10.5v2.5',
};
function icon(name) {
  const svg = document.createElementNS(NS, 'svg');
  svg.setAttribute('viewBox', '0 0 16 16');
  svg.setAttribute('aria-hidden', 'true');
  const p = document.createElementNS(NS, 'path');
  p.setAttribute('d', ICONS[name] || '');
  svg.appendChild(p);
  return svg;
}

/* LibreOffice's standard colours, as its palette has them: greys, the twelve, lighter, darker */
const PALETTE = [
  '000000', '111111', '1c1c1c', '333333', '666666', '808080', '999999', 'b2b2b2', 'cccccc', 'dddddd', 'eeeeee', 'ffffff',
  'ffff00', 'ffbf00', 'ff8000', 'ff4000', 'ff0000', 'bf0041', '800080', '55308d', '2a6099', '158466', '00a933', '81d41a',
  'ffffd7', 'fff5ce', 'ffdbb6', 'ffd8ce', 'ffd7d7', 'f7d1d5', 'e0c2cd', 'dedce6', 'dee6ef', 'dee7e5', 'dde8cb', 'f6f9d4',
  'ffffa6', 'ffe994', 'ffb66c', 'ffaa95', 'ffa6a6', 'ec9ba4', 'bf819e', 'b7b3ca', 'b4c7dc', 'b3cac7', 'afd095', 'e8f2a1',
  'ffff6d', 'ffde59', 'ff972f', 'ff7b59', 'ff6d6d', 'e16173', 'a1467e', '8e86ae', '729fcf', '81aca6', '77bc65', 'd4ea6b',
  'e6e64c', 'ffbf00', 'ff8000', 'ff4000', 'c9211e', 'a7074b', '780373', '5b277d', '355269', '1e6a39', '468a1a', '7e9f13',
  '996600', 'b47804', 'b85c00', 'be480a', '8d281e', '611729', '4e102d', '3b1d4b', '2a4f6c', '224b12', '355e00', '596013',
];
const SIZES = [6, 7, 8, 9, 10, 10.5, 11, 12, 13, 14, 15, 16, 18, 20, 22, 24, 26, 28, 32, 36, 40, 44, 48, 54, 60, 66, 72, 80, 88, 96];

/* the bar of each kind: groups of items. c: the command; i: its icon, or s: a letter; t: what it
   does; on: a toggle (its state a boolean); ro: kept when it may not be changed; act: the page's */
const UNDO = [{ c: '.uno:Undo', i: 'undo', t: 'undo (ctrl+z)' }, { c: '.uno:Redo', i: 'redo', t: 'redo (ctrl+y)' }];
const CHARS = [
  { c: '.uno:Bold', s: 'B', cls: 'ob-b', t: 'bold (ctrl+b)', on: 1 },
  { c: '.uno:Italic', s: 'I', cls: 'ob-i', t: 'italic (ctrl+i)', on: 1 },
  { c: '.uno:Underline', s: 'U', cls: 'ob-u', t: 'underline (ctrl+u)', on: 1 },
  { c: '.uno:Strikeout', s: 'S', cls: 'ob-s', t: 'strike through', on: 1 },
];
const SCRIPTS = [
  { c: '.uno:SuperScript', s: 'x²', t: 'superscript', on: 1 },
  { c: '.uno:SubScript', s: 'x₂', t: 'subscript', on: 1 },
  { c: '.uno:ResetAttributes', i: 'clear', t: 'clear direct formatting (ctrl+m)' },
];
const FONT = [{ sel: 'font', c: '.uno:CharFontName', t: 'font' }, { sel: 'size', c: '.uno:FontHeight', t: 'size, points' }];
const PARAS = [
  { c: '.uno:LeftPara', i: 'left', t: 'align left', on: 1 },
  { c: '.uno:CenterPara', i: 'center', t: 'center', on: 1 },
  { c: '.uno:RightPara', i: 'right', t: 'align right', on: 1 },
  { c: '.uno:JustifyPara', i: 'justify', t: 'justify', on: 1 },
];
const LISTS = [
  { c: '.uno:DefaultBullet', i: 'bullets', t: 'bulleted list', on: 1 },
  { c: '.uno:DefaultNumbering', i: 'numbers', t: 'numbered list', on: 1 },
  { c: '.uno:DecrementIndent', i: 'outdent', t: 'less indent' },
  { c: '.uno:IncrementIndent', i: 'indent', t: 'more indent' },
];
const RIGHT = [
  { act: 'find', i: 'find', t: 'find and replace (ctrl+h)', ro: 1, c: '.uno:SearchDialog' },
  { act: 'comments', i: 'side', t: 'comments: the side panel', ro: 1 },
  { act: 'menus', i: 'menu', t: "LibreOffice's own menus, for everything else", ro: 1 },
];
const BARS = {
  text: [
    UNDO,
    [{ sel: 'style', c: '.uno:StyleApply', t: 'paragraph style' }, ...FONT],
    [...CHARS, ...SCRIPTS],
    [{ col: '.uno:Color', arg: 'Color', i: 'A', t: 'text colour', auto: 'automatic' }, { col: '.uno:CharBackColor', arg: 'CharBackColor', i: 'hl', t: 'highlighting', auto: 'none', last: 'ffff00' }],
    PARAS,
    LISTS,
    [{ c: '.uno:InsertTable', i: 'table', t: 'insert a table' }, { act: 'picture', i: 'picture', t: 'insert a picture from this device', c: '.uno:InsertGraphic' },
      { c: '.uno:HyperlinkDialog', i: 'link', t: 'insert a link (ctrl+k)' }, { c: '.uno:InsertAnnotation', i: 'comment', t: 'insert a comment (ctrl+alt+c)' },
      { c: '.uno:InsertPagebreak', i: 'pagebreak', t: 'page break (ctrl+enter)' }],
  ],
  sheet: [
    UNDO,
    FONT,
    CHARS.slice(0, 3),
    [{ col: '.uno:Color', arg: 'Color', i: 'A', t: 'text colour', auto: 'automatic' }, { col: '.uno:BackgroundColor', arg: 'BackgroundColor', i: 'bg', t: 'cell background', auto: 'none', last: 'ffff00' }],
    [{ c: '.uno:AlignLeft', i: 'left', t: 'align left', on: 1 }, { c: '.uno:AlignHorizontalCenter', i: 'center', t: 'center', on: 1 }, { c: '.uno:AlignRight', i: 'right', t: 'align right', on: 1 },
      { c: '.uno:AlignTop', i: 'top', t: 'top', on: 1 }, { c: '.uno:AlignVCenter', i: 'middle', t: 'middle', on: 1 }, { c: '.uno:AlignBottom', i: 'bottom', t: 'bottom', on: 1 }],
    [{ c: '.uno:WrapText', i: 'wrap', t: 'wrap text', on: 1 }, { c: '.uno:ToggleMergeCells', i: 'merge', t: 'merge and center cells', on: 1 }],
    [{ c: '.uno:NumberFormatCurrency', s: '¤', t: 'currency', on: 1 }, { c: '.uno:NumberFormatPercent', s: '%', t: 'percent', on: 1 },
      { c: '.uno:NumberFormatDecimal', s: '0.0', t: 'number', on: 1 },
      { c: '.uno:NumberFormatIncDecimals', s: '+.0', t: 'more decimal places' }, { c: '.uno:NumberFormatDecDecimals', s: '−.0', t: 'fewer decimal places' }],
    [{ c: '.uno:InsertRowsBefore', i: 'rowAdd', t: 'insert a row above' }, { c: '.uno:InsertColumnsBefore', i: 'colAdd', t: 'insert a column before' },
      { c: '.uno:DeleteRows', i: 'rowDel', t: 'delete the rows' }, { c: '.uno:DeleteColumns', i: 'colDel', t: 'delete the columns' }],
    [{ c: '.uno:SortAscending', i: 'sortUp', t: 'sort ascending' }, { c: '.uno:SortDescending', i: 'sortDown', t: 'sort descending' },
      { c: '.uno:DataFilterAutoFilter', i: 'filter', t: 'autofilter', on: 1 }, { c: '.uno:FreezePanes', i: 'freeze', t: 'freeze rows and columns', on: 1 }],
    [{ c: '.uno:AutoSum', s: 'Σ', t: 'sum' }, { c: '.uno:FunctionDialog', s: 'ƒx', t: 'function wizard (ctrl+f2)' }],
    [{ c: '.uno:InsertObjectChart', i: 'chart', t: 'insert a chart' }, { act: 'picture', i: 'picture', t: 'insert a picture from this device', c: '.uno:InsertGraphic' },
      { c: '.uno:HyperlinkDialog', i: 'link', t: 'insert a link (ctrl+k)' }, { c: '.uno:InsertAnnotation', i: 'comment', t: 'insert a comment (ctrl+alt+c)' }],
  ],
  slides: [
    UNDO,
    [{ c: '.uno:InsertPage', i: 'slideAdd', t: 'new slide' }, { c: '.uno:DuplicatePage', i: 'slideCopy', t: 'duplicate the slide' }, { c: '.uno:DeletePage', i: 'slideDel', t: 'delete the slide' }],
    [{ c: '.uno:Text', i: 'textbox', t: 'text box', on: 1 }, { c: '.uno:Rect', i: 'rect', t: 'rectangle', on: 1 }, { c: '.uno:Ellipse', i: 'ellipse', t: 'ellipse', on: 1 }, { c: '.uno:Line', i: 'line', t: 'line', on: 1 },
      { act: 'picture', i: 'picture', t: 'insert a picture from this device', c: '.uno:InsertGraphic' }, { c: '.uno:InsertTable', i: 'table', t: 'insert a table' }],
    FONT,
    CHARS,
    [{ col: '.uno:Color', arg: 'Color', i: 'A', t: 'text colour', auto: 'automatic' }, { col: '.uno:CharBackColor', arg: 'CharBackColor', i: 'hl', t: 'highlighting', auto: 'none', last: 'ffff00' }],
    PARAS.slice(0, 3),
    LISTS.slice(0, 2),
    [{ c: '.uno:Presentation', i: 'present', t: 'start the slide show (f5)' }, { c: '.uno:InsertAnnotation', i: 'comment', t: 'insert a comment' }],
  ],
};
BARS.draw = BARS.slides.map(g => g.filter(x => x.c !== '.uno:Presentation')).map(g => g.map(x => (x.c === '.uno:InsertPage' ? { ...x, t: 'new page' } : x.c === '.uno:DuplicatePage' ? { ...x, t: 'duplicate the page' } : x.c === '.uno:DeletePage' ? { ...x, t: 'delete the page' } : x)));

const el = (tag, attrs, ...kids) => {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v === null || v === undefined || v === false) continue;
    if (k === 'text') e.textContent = v;
    else if (k === 'class') e.className = v;
    else e.setAttribute(k, v === true ? '' : v);
  }
  for (const k of kids.flat()) if (k) e.append(k);
  return e;
};
const hex = n => '#' + ((n >>> 0) & 0xffffff).toString(16).padStart(6, '0');
const num = h => parseInt(h.replace('#', ''), 16);

class OfficeBar {
  constructor(host, opts) {
    this.opts = opts || {};
    this.kind = BARS[this.opts.kind] ? this.opts.kind : 'text';
    this.host = host;
    this.items = new Map();   // command -> [{item, el}]
    this.acts = new Map();    // the page's act -> el
    this.pop = null;
    host.classList.add('toolbar', 'officebar');
    host.replaceChildren();
    // an editor of osada's: only the commands it has, and its own after them
    const only = this.opts.only ? new Set(this.opts.only) : null, acts = this.opts.acts ? new Set(this.opts.acts) : null;
    const has = x => (x.act ? !acts || acts.has(x.act) : !only || only.has(x.c || x.col));
    const mine = x => x && (!this.opts.readOnly || x.ro);
    const groups = BARS[this.kind].map(g => g.filter(x => mine(x) && has(x))).concat((this.opts.extra || []).map(g => g.filter(mine))).filter(g => g.length);
    groups.forEach((g, gi) => {
      if (gi) host.append(el('span', { class: 'sep' }));
      for (const x of g) host.append(x.node || this.make(x));
    });
    host.append(el('span', { class: 'spacer' }));
    for (const x of RIGHT) if (has(x)) host.append(this.make(x));
    this.onDoc = e => { if (this.pop && !this.pop.contains(e.target) && !e.target.closest('.ob-more')) this.closePop(); };
    document.addEventListener('mousedown', this.onDoc, true);
  }

  destroy() { document.removeEventListener('mousedown', this.onDoc, true); this.closePop(); }

  /* the commands whose state the bar shows (and those it hides when the document has not) */
  commands() { return [...this.items.keys()]; }

  focus() { if (this.opts.focus) this.opts.focus(); }
  run(c, args) { if (this.opts.run) this.opts.run(c, args); this.focus(); }

  button(x, onClick) {
    const b = el('button', { type: 'button', class: 'ob-btn' + (x.cls ? ' ' + x.cls : ''), title: tx(x.t), 'aria-label': tx(x.t) });
    if (x.i && ICONS[x.i]) b.append(icon(x.i)); else b.append(el('span', { class: 'ob-s', text: x.s || x.i || '' }));
    // the document keeps its selection and the keyboard
    b.addEventListener('mousedown', e => e.preventDefault());
    b.addEventListener('click', onClick);
    return b;
  }

  keep(c, x, node) {
    if (!c) return;
    if (!this.items.has(c)) this.items.set(c, []);
    this.items.get(c).push({ x, el: node });
  }

  make(x) {
    const el = this.make1(x);
    // Round 36: what changes the document is off while the page only looks (looking())
    if (el && !x.ro) el.classList.add('ob-edit');
    return el;
  }
  // Round 36: looking at a file the person may change: the bar is the editor's, what changes it off
  looking(on) { this.host.classList.toggle('looking', !!on); }
  make1(x) {
    if (x.act) {
      const b = this.button(x, () => { if (this.opts.act) this.opts.act(x.act); this.focus(); });
      this.acts.set(x.act, b);
      // the page's own, which still follows its command's state (insert a picture: not in a read-only text)
      if (x.c) this.keep(x.c, { ...x, on: 0 }, b);
      return b;
    }
    if (x.sel) return this.select(x);
    if (x.col) return this.colour(x);
    const b = this.button(x, () => this.run(x.c));
    this.keep(x.c, x, b);
    return b;
  }

  select(x) {
    const s = el('select', { class: 'ob-sel ob-' + x.sel, title: tx(x.t), 'aria-label': tx(x.t) });
    if (x.sel === 'size') {
      for (const n of SIZES) s.append(el('option', { value: String(n), text: String(n) }));
    }
    s.addEventListener('change', () => {
      const v = s.value;
      if (!v) return;
      if (x.sel === 'size') this.run('.uno:FontHeight', [['FontHeight.Height', +v, 'float']]);
      else if (x.sel === 'font') this.run('.uno:CharFontName', [['CharFontName.FamilyName', v]]);
      else if (x.sel === 'style') this.run('.uno:StyleApply', [['Style', v], ['FamilyName', 'ParagraphStyles']]);
    });
    this.keep(x.c, x, s);
    return s;
  }

  /* a colour: the button gives the last one chosen, its arrow the palette */
  colour(x) {
    const key = 'osada.colour' + x.col;
    let last = null;
    try { last = localStorage.getItem(key); } catch (e) { /* none kept */ }
    last = last || x.last || 'c9211e';
    const swatch = el('i', { class: 'ob-swatch' });
    const face = x.i === 'A' ? el('span', { class: 'ob-s ob-a', text: 'A' }) : icon(x.i);
    const apply = v => this.run(x.col, [[x.arg, v, 'long']]);
    const b = el('button', { type: 'button', class: 'ob-btn ob-col', title: tx(x.t), 'aria-label': tx(x.t) }, face, swatch);
    const set = h => { last = h; swatch.style.background = '#' + h; try { localStorage.setItem(key, h); } catch (e) { /* not kept */ } };
    swatch.style.background = '#' + last;
    b.addEventListener('mousedown', e => e.preventDefault());
    b.addEventListener('click', () => apply(num(last)));
    const more = el('button', { type: 'button', class: 'ob-btn ob-more', title: tx(x.t) + ': ' + tx('other colours'), 'aria-label': tx(x.t) + ': ' + tx('other colours'), text: '▾' });
    more.addEventListener('mousedown', e => e.preventDefault());
    more.addEventListener('click', () => {
      if (this.pop && this.pop.dataset.for === x.col) { this.closePop(); return; }
      const grid = el('div', { class: 'ob-palette' });
      for (const h of PALETTE) {
        const c = el('button', { type: 'button', class: 'ob-c', title: '#' + h, 'aria-label': '#' + h });
        c.style.background = '#' + h;
        c.addEventListener('mousedown', e => e.preventDefault());
        c.addEventListener('click', () => { set(h); this.closePop(); apply(num(h)); });
        grid.append(c);
      }
      const auto = el('button', { type: 'button', class: 'ob-auto', text: tx(x.auto) });
      auto.addEventListener('mousedown', e => e.preventDefault());
      auto.addEventListener('click', () => { this.closePop(); apply(-1); });
      const pick = el('input', { type: 'color', value: '#' + last, title: tx('any colour') });
      pick.addEventListener('change', () => { const h = pick.value.slice(1); set(h); this.closePop(); apply(num(h)); });
      this.openPop(more, el('div', { class: 'win ob-pop' }, auto, grid, el('label', { class: 'ob-any' }, pick, ' ' + tx('any colour'))), x.col);
    });
    const wrap = el('span', { class: 'ob-split' }, b, more);
    this.keep(x.col, { ...x, on: 0 }, wrap);
    return wrap;
  }

  openPop(at, pop, id) {
    this.closePop();
    pop.dataset.for = id;
    document.body.append(pop);
    const r = at.getBoundingClientRect();
    pop.style.left = Math.max(4, Math.min(r.left, window.innerWidth - pop.offsetWidth - 4)) + 'px';
    pop.style.top = (r.bottom + 2) + 'px';
    this.pop = pop;
  }
  closePop() { if (this.pop) { this.pop.remove(); this.pop = null; } }

  fonts(list) {
    for (const { el: s } of this.items.get('.uno:CharFontName') || []) {
      const cur = s.value;
      s.replaceChildren(...list.map(f => el('option', { value: f, text: f })));
      if (cur) this.option(s, cur);
    }
  }
  styles(list) {
    for (const { el: s } of this.items.get('.uno:StyleApply') || []) {
      const cur = s.value;
      s.replaceChildren(...list.map(st => el('option', { value: st.display, text: st.display })));
      if (cur) this.option(s, cur);
    }
  }
  // a value the list has not (a font the document names, a style of its own): there while it is
  option(s, v) {
    if (![...s.options].some(o => o.value === v)) {
      for (const o of [...s.options]) if (o.dataset.extra) o.remove();
      const o = el('option', { value: v, text: v });
      o.dataset.extra = '1';
      s.prepend(o);
    }
    s.value = v;
  }

  /* the state of a command, as its editor says */
  set(c, enabled, v, none) {
    for (const { x, el: node } of this.items.get(c) || []) {
      if (none) { node.hidden = true; continue; }
      node.hidden = false;
      if (node.classList.contains('ob-split')) { for (const b of node.querySelectorAll('button')) b.disabled = !enabled; continue; }
      if (node.tagName === 'SELECT') {
        node.disabled = !enabled;
        if (document.activeElement === node) continue;
        if (x.sel === 'font' && v && v.Name) this.option(node, v.Name);
        else if (x.sel === 'size' && v && typeof v.Height === 'number' && v.Height > 0) this.option(node, String(Math.round(v.Height * 10) / 10));
        else if (x.sel === 'style' && v && typeof v.StyleName === 'string') this.option(node, v.StyleName);
        else if (enabled === false || !v) this.option(node, '');
        continue;
      }
      node.disabled = !enabled;
      if (x.on) node.classList.toggle('on', v === true);
      if (c === '.uno:Undo' || c === '.uno:Redo') node.title = enabled && typeof v === 'string' && v ? v.toLowerCase() : tx(x.t);
    }
    // a group all of whose buttons are hidden: its separator too
    this.tidy();
  }
  tidy() {
    if (this.tidyT) return;
    this.tidyT = requestAnimationFrame(() => {
      this.tidyT = 0;
      const groups = [[]], seps = [];
      for (const n of this.host.children) {
        if (n.classList.contains('spacer')) break;
        if (n.classList.contains('sep')) { seps.push(n); groups.push([]); } else groups[groups.length - 1].push(n);
      }
      const shown = groups.map(g => g.some(n => !n.hidden));
      // a separator between two groups that show something
      let before = shown[0];
      seps.forEach((sep, i) => { sep.hidden = !(before && shown[i + 1]); if (shown[i + 1]) before = true; });
    });
  }

  /* the page's toggles (the comments panel, LibreOffice's menus): pressed or not */
  press(act, on) { const b = this.acts.get(act); if (b) b.classList.toggle('on', !!on); }
}

/* LibreOffice's fonts for osada's own editors (Round 33): the engine's own files, served from its
   package (<office>/soffice.data/instdir/share/fonts/truetype/<file>, websrv.rs), each one loaded
   when a page first uses it; the device's own font of the same name first. The fonts Microsoft's
   documents name, as LibreOffice replaces them (its VCL.xcu): Times New Roman by Liberation Serif,
   Arial by Liberation Sans, Calibri by Carlito, Cambria by Caladea. Not the DejaVu fonts: osada's
   own look names DejaVu Sans Mono first, and would take it from here too. */
const FACES = {
  'Liberation Serif': ['LiberationSerif-Regular', 'LiberationSerif-Bold', 'LiberationSerif-Italic', 'LiberationSerif-BoldItalic'],
  'Liberation Sans': ['LiberationSans-Regular', 'LiberationSans-Bold', 'LiberationSans-Italic', 'LiberationSans-BoldItalic'],
  'Liberation Sans Narrow': ['LiberationSansNarrow-Regular', 'LiberationSansNarrow-Bold', 'LiberationSansNarrow-Italic', 'LiberationSansNarrow-BoldItalic'],
  'Liberation Mono': ['LiberationMono-Regular', 'LiberationMono-Bold', 'LiberationMono-Italic', 'LiberationMono-BoldItalic'],
  'Carlito': ['Carlito-Regular', 'Carlito-Bold', 'Carlito-Italic', 'Carlito-BoldItalic'],
  'Caladea': ['Caladea-Regular', 'Caladea-Bold', 'Caladea-Italic', 'Caladea-BoldItalic'],
  'Linux Libertine G': ['LinLibertine_R_G', 'LinLibertine_RB_G', 'LinLibertine_RI_G', 'LinLibertine_RBI_G'],
  'Linux Biolinum G': ['LinBiolinum_R_G', 'LinBiolinum_RB_G', 'LinBiolinum_RI_G', null],
  'Noto Sans': ['NotoSans-Regular', 'NotoSans-Bold', 'NotoSans-Italic', 'NotoSans-BoldItalic'],
  'Noto Serif': ['NotoSerif-Regular', 'NotoSerif-Bold', 'NotoSerif-Italic', 'NotoSerif-BoldItalic'],
  'Rubik': ['Rubik-Regular', 'Rubik-Bold', 'Rubik-Italic', 'Rubik-BoldItalic'],
};
const ALIASES = { 'Times New Roman': 'Liberation Serif', 'Times': 'Liberation Serif', 'Arial': 'Liberation Sans', 'Helvetica': 'Liberation Sans',
  'Arial Narrow': 'Liberation Sans Narrow', 'Courier New': 'Liberation Mono', 'Courier': 'Liberation Mono', 'Calibri': 'Carlito', 'Cambria': 'Caladea' };
const FACE_STYLES = [['400', 'normal', ''], ['700', 'normal', ' Bold'], ['400', 'italic', ' Italic'], ['700', 'italic', ' Bold Italic']];
let fontsFrom = null;
/* base: the office's page (S.me.office, '/web/<name>/'); once a page */
function engineFonts(base) {
  if (fontsFrom || !base || typeof FontFace !== 'function' || !document.fonts) return;
  fontsFrom = base;
  const add = (family, file, [weight, style, name]) => {
    if (!file) return;
    const src = `local(${JSON.stringify(family + name)}), url(${base}soffice.data/instdir/share/fonts/truetype/${file}.ttf) format('truetype')`;
    try { document.fonts.add(new FontFace(family, src, { weight, style })); } catch (e) { /* not this one */ }
  };
  for (const [family, files] of Object.entries(FACES)) files.forEach((f, i) => add(family, f, FACE_STYLES[i]));
  for (const [alias, family] of Object.entries(ALIASES)) FACES[family].forEach((f, i) => add(alias, f, FACE_STYLES[i]));
}
const FONTS = Object.keys(FACES);

if (typeof part === 'function') part('officebar', () => ({ OfficeBar, ICONS, PALETTE, engineFonts, FONTS, ALIASES }));
else window.OfficeBar = OfficeBar;
})();
