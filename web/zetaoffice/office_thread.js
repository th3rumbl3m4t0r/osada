/* osada's office (Round 28), in LibreOffice's thread: opens the file it is told, tells the page
   when it changes, makes the file to save (in the format it came in, LibreOffice's own Save does
   the same through the page), and takes in what someone else saved (office_merge.js) in place.
   Basic and VBA: a file's macros run when the person says so (the page asks before it opens).
   Requests from the page: {id, cmd, ...}; answers {id, ok, ...} or {id, error}. Derived from
   zetajs's examples/web-office (MIT, allotropia). */
'use strict';

let zetajs, css, ctx, desktop, toolkit;
let doc = null, frame = null, kind = 'other', filter = '', filterOptions = '';
// what changed since the page last packed: a counter the page compares
let rev = 0, packedRev = -1;
// our own work on the document (saving it, taking theirs in) is no change made here
let quiet = 0;
const still = f => { quiet++; try { return f(); } finally { quiet--; } };
// the file as it was when it and the document last agreed (a path in LibreOffice's file system,
// kept by the page), and its model once a merge needed it (Round 29: the model was taken at every
// save, the whole document read through UNO, and the office stood still while it was)
let baseFile = '', base = null;
let interceptor = null;
// the tests' hook (the page opened with #test): JavaScript run here
let testing = false;

const post = m => zetajs.mainPort.postMessage(m);
const pv = (Name, Value) => new css.beans.PropertyValue({ Name, Value });
// a number as LibreOffice's short (a plain JavaScript number goes as a double, which a descriptor's
// MacroExecutionMode does not take: it was left out, and the default is never to run macros)
const short = n => new zetajs.Any(zetajs.type.short, n);
const msgOf = err => {
  let message = String((err && err.message) || err);
  try { const x = zetajs.catchUnoException(err); if (x && x.Message) message = x.Message; } catch (e) { /* not UNO's */ }
  return message;
};

/* ---- LibreOffice's settings for osada: no "keep the format?" question, macros on asking,
   VBA code loaded and run, the person's name on comments and tracked changes ---- */
function setConfig(path, values) {
  try {
    // the singleton by its name (older zeta.js's singletons give undefined for an interface)
    const cp = zetajs.fromAny(ctx.getValueByName('/singletons/com.sun.star.configuration.theDefaultProvider'));
    const acc = cp.createInstanceWithArguments('com.sun.star.configuration.ConfigurationUpdateAccess', [pv('nodepath', path)]);
    for (const [k, v] of Object.entries(values)) {
      try { acc.replaceByName(k, v); } catch (e) { try { acc.setPropertyValue(k, v); } catch (e2) { console.warn('office: setting', path, k, msgOf(e2)); } }
    }
    acc.commitChanges();
  } catch (e) { console.warn('office: settings', path, msgOf(e)); }
}
// LibreOffice's user as osada's (comments and tracked changes are theirs); asUser: someone else's
// for a moment (Round 32: a note made from osada's file page is its writer's, and a note's author is
// LibreOffice's user's when it is made)
let who = null;
function userData(name, mail) {
  const parts = String(name || '').trim().split(/\s+/).filter(Boolean);
  return { givenname: parts.slice(0, -1).join(' ') || parts[0] || '', sn: parts.length > 1 ? parts[parts.length - 1] : '', initials: parts.map(p => p[0]).join('').slice(0, 4), mail: mail || '' };
}
function asUser(name, f) {
  setConfig('/org.openoffice.UserProfile/Data', userData(name, ''));
  try { return f(); } finally { setConfig('/org.openoffice.UserProfile/Data', userData(who && who.name, who && who.mail)); }
}
function settings(user, look) {
  setConfig('/org.openoffice.Office.Common/Save/Document', { WarnAlienFormat: false, CreateBackup: false, AutoSave: false });
  setConfig('/org.openoffice.Office.Common/Security/Scripting', { MacroSecurityLevel: 1, DisableMacrosExecution: false });
  for (const app of ['Calc', 'Writer']) setConfig(`/org.openoffice.Office.${app}/Filter/Import/VBA`, { Load: true, Executable: true, Save: true });
  setConfig('/org.openoffice.Office.Impress/Filter/Import/VBA', { Load: true, Save: true });
  // LibreOffice's own look as osada's (Round 29): night or day, its icons to match
  if (look) {
    const dark = look.theme === 'night';
    setConfig('/org.openoffice.Office.Common/Misc', { SymbolStyle: dark ? 'colibre_dark' : 'colibre' });
    setConfig('/org.openoffice.Office.Common/Appearance', { ApplicationAppearance: short(dark ? 2 : 1) });
    setConfig('/org.openoffice.Office.Common/Misc', { ApplicationAppearance: short(dark ? 2 : 1) });
  }
  if (user && user.name) {
    who = user;
    setConfig('/org.openoffice.UserProfile/Data', userData(user.name, user.mail));
  }
}

/* ---- what the page cannot do in LibreOffice's window: its own Save, Save As, print, PDF, close
   and open go to the page ---- */
const OURS = {
  '.uno:Save': 'save', '.uno:SaveAs': 'saveas', '.uno:SaveACopy': 'saveas', '.uno:SaveAsRemote': 'saveas',
  '.uno:ExportToPDF': 'pdf', '.uno:ExportDirectToPDF': 'pdf', '.uno:ExportTo': 'saveas',
  '.uno:Print': 'print', '.uno:PrintDefault': 'print', '.uno:PrintPreview': 'print',
  '.uno:CloseDoc': 'close', '.uno:CloseWin': 'close', '.uno:Quit': 'close', '.uno:Open': 'open', '.uno:OpenRemote': 'open',
  '.uno:SendMail': 'share', '.uno:SendMailDocAsPDF': 'share', '.uno:SendMailDocAsMS': 'share', '.uno:SendMailDocAsOOo': 'share',
  '.uno:VersionDialog': 'versions', '.uno:Reload': 'reload',
};
function intercept() {
  if (!frame || interceptor) return;
  const ourDispatch = zetajs.unoObject([css.frame.XDispatch], {
    dispatch(url) { post({ cmd: 'uno', what: OURS[url.Complete] || OURS[url.Main] || url.Complete }); },
    addStatusListener(l, url) {
      try { l.statusChanged(new css.frame.FeatureStateEvent({ FeatureURL: url, IsEnabled: true, Requery: false, State: undefined })); } catch (e) { /* fine */ }
    },
    removeStatusListener() {},
  });
  let slave = null, master = null;
  // only the commands that come to the page (XInterceptorInfo: LibreOffice asks this interceptor
  // for these URLs alone). Round 30: without it LibreOffice asked it for every command of its
  // menus and toolbars, 515 each time a cell's editing began or ended, each through JavaScript:
  // the office stood still a second at the first key typed into a cell and again at Enter
  const urls = Object.keys(OURS).flatMap(u => [u, u + '?*']);
  interceptor = zetajs.unoObject([css.frame.XDispatchProviderInterceptor, css.frame.XInterceptorInfo], {
    getInterceptedURLs() { return urls; },
    getSlaveDispatchProvider() { return slave; },
    setSlaveDispatchProvider(p) { slave = p; },
    getMasterDispatchProvider() { return master; },
    setMasterDispatchProvider(p) { master = p; },
    queryDispatch(url, target, flags) {
      if (OURS[url.Complete] || OURS[url.Main]) return ourDispatch;
      return slave ? slave.queryDispatch(url, target, flags) : null;
    },
    queryDispatches(reqs) { return reqs.map(r => this.queryDispatch(r.FeatureURL, r.FrameName, r.SearchFlags)); },
  });
  frame.registerDispatchProviderInterceptor(interceptor);
}

/* ---- the document: open, watch ---- */
function watch(d) {
  const ml = zetajs.unoObject([css.util.XModifyListener], {
    modified() { if (quiet) return; rev++; post({ cmd: 'modified', on: safeModified(), rev }); cellsChanged(); },
    disposing() {},
  });
  d.addModifyListener(ml);
  const el = zetajs.unoObject([css.document.XDocumentEventListener], {
    documentEventOccured(ev) {
      const n = ev.EventName;
      if (n === 'OnModifyChanged') { if (!quiet) post({ cmd: 'modified', on: safeModified(), rev }); }
      else if (n === 'OnSaveAsDone' || n === 'OnSaveToDone' || n === 'OnCopyToDone') post({ cmd: 'stored', url: d.getURL(), event: n });
    },
    disposing() {},
  });
  d.addDocumentEventListener(el);
}
const safeModified = () => { try { return !!doc.isModified(); } catch (e) { return false; } };
function argsOf(d) {
  const out = {};
  try { for (const a of d.getArgs()) out[a.Name] = a.Value; } catch (e) { /* none */ }
  return out;
}

/* LibreOffice asks the person while it opens a file (its macros: run them?; a password) only
   with an interaction handler, as its own File > Open has; without one, the answer is no */
function asking() {
  try { return [pv('InteractionHandler', css.task.InteractionHandler.createWithParent(ctx, null))]; } catch (e) { console.warn('office: interaction handler', msgOf(e)); return []; }
}

/* the page asked the person about the file's macros (true: run them, false: not; undefined: none
   in it, LibreOffice's settings); the same again when it is reloaded */
let macroMode = null;
function modeOf(macros) {
  const M = css.document.MacroExecMode;
  return macros === true ? M.ALWAYS_EXECUTE_NO_WARN : macros === false ? M.NEVER_EXECUTE : M.USE_CONFIG;
}

function open(url, ro, user, macros, look, basePath) {
  settings(user, look);
  macroMode = modeOf(macros);
  const args = [pv('MacroExecutionMode', short(macroMode)), ...asking()];
  if (ro) args.push(pv('ReadOnly', true));
  doc = desktop.loadComponentFromURL(url, '_default', 0, args);
  if (!doc) throw new Error('it is no document LibreOffice knows');
  const a = argsOf(doc);
  filter = a.FilterName || '';
  filterOptions = a.FilterOptions || '';
  kind = OM.kindOf(doc);
  frame = doc.getCurrentController().getFrame();
  watch(doc);
  intercept();
  frame.getContainerWindow().FullScreen = true;
  try { bars(false); } catch (e) { console.warn('office: bars', msgOf(e)); }
  baseFile = basePath || '';
  base = null;
  rev = 0; packedRev = -1;
  cellsStart();
  return { kind, filter };
}

/* Round 34: another file in the same window (osada's file page goes through the person's files with
   one LibreOffice); the first one as open() */
function openHere(url, ro, user, macros, look, basePath) {
  if (!frame || !doc) return open(url, ro, user, macros, look, basePath);
  macroMode = modeOf(macros);
  const args = [pv('MacroExecutionMode', short(macroMode)), ...asking()];
  if (ro) args.push(pv('ReadOnly', true));
  try { unwatch(); } catch (e) { /* none */ }
  try { doc.setModified(false); } catch (e) { /* fine */ }
  const nd = frame.loadComponentFromURL(url, '_self', 0, args);
  if (!nd) throw new Error('it is no document LibreOffice knows');
  doc = nd;
  const a = argsOf(doc);
  filter = a.FilterName || '';
  filterOptions = a.FilterOptions || '';
  kind = OM.kindOf(doc);
  watch(doc);
  menus = false;
  try { bars(false); } catch (e) { console.warn('office: bars', msgOf(e)); }
  baseFile = basePath || '';
  base = null;
  rev = 0; packedRev = -1;
  cellsStart();
  return { kind, filter };
}

/* where the person is (Round 31), for the others to see: a sheet's cell or range, a page, a slide */
const colName = c => { let s = ''; for (let n = c + 1; n > 0; n = Math.floor((n - 1) / 26)) s = String.fromCharCode(65 + ((n - 1) % 26)) + s; return s; };
const plain = x => { try { return zetajs.fromAny(x); } catch (e) { return x; } };
function place() {
  try {
    const ctrl = doc.getCurrentController();
    if (kind === 'sheet') {
      const sheet = ctrl.getActiveSheet().getName();
      let cell = '', range = '';
      try {
        const a = plain(ctrl.getSelection()).getRangeAddress();
        cell = colName(a.StartColumn) + (a.StartRow + 1);
        if (a.EndColumn !== a.StartColumn || a.EndRow !== a.StartRow) range = cell + ':' + colName(a.EndColumn) + (a.EndRow + 1);
      } catch (e) { /* several ranges, a shape: the sheet only */ }
      return range ? { sheet, cell, range, text: sheet + '!' + range } : { sheet, cell, text: sheet + (cell ? '!' + cell : '') };
    }
    if (kind === 'text') { const page = ctrl.getViewCursor().getPage(); return { page, text: 'page ' + page }; }
    if (kind === 'slides' || kind === 'draw') {
      const n = plain(ctrl.getCurrentPage().getPropertyValue('Number'));
      return { slide: n, text: (kind === 'draw' ? 'page ' : 'slide ') + n };
    }
  } catch (e) { /* somewhere */ }
  return null;
}

/* a modal dialog is open (more than the document's window shows): not now */
function busy() {
  try {
    if (!toolkit) toolkit = css.awt.Toolkit.create(ctx);
    const n = toolkit.getTopWindowCount();
    let shown = 0;
    for (let i = 0; i < n; i++) { const w = toolkit.getTopWindow(i); try { if (w && w.isVisible()) shown++; } catch (e) { /* gone */ } }
    return shown > 1;
  } catch (e) { return false; }
}

/* the file as it is now, in its format, at `to` (LibreOffice's file system); the document stays
   where it is (its URL, modified) */
function packArgs() {
  const args = [pv('Overwrite', true)];
  if (filter) args.push(pv('FilterName', filter));
  if (filterOptions) args.push(pv('FilterOptions', filterOptions));
  return args;
}
function pack(to) {
  const at = rev;
  still(() => doc.storeToURL('file://' + to, packArgs()));
  packedRev = at;
  return { rev: at };
}
/* the page stored what pack made (and keeps it as the base file): unchanged since, the document
   is saved */
function saved(r, basePath) {
  if (basePath) { baseFile = basePath; base = null; }
  if (r === rev) still(() => { try { doc.setModified(false); } catch (e) { /* read only */ } });
  return { modified: safeModified() };
}
/* a file's model: loaded hidden, read, closed */
function modelOfFile(path) {
  const d = desktop.loadComponentFromURL('file://' + path, '_blank', 0, [pv('Hidden', true), pv('ReadOnly', true), pv('MacroExecutionMode', short(css.document.MacroExecMode.NEVER_EXECUTE))]);
  if (!d) throw new Error('LibreOffice cannot read ' + path);
  try { return OM.model(d); } finally { try { d.close(true); } catch (e) { try { d.dispose(); } catch (e2) { /* gone */ } } }
}
/* a copy in another format (Save As, PDF) at `to` */
function exportAs(to, filterName, options) {
  const args = [pv('Overwrite', true), pv('FilterName', filterName)];
  if (options) args.push(pv('FilterOptions', options));
  still(() => doc.storeToURL('file://' + to, args));
  return {};
}

/* what someone else saved (a file at `path`) into the document here; nothing of theirs is lost
   only where both changed the same place (theirs is then kept by the page as a copy) */
function merge(path, minePath) {
  const before = rev, wasModified = safeModified();
  quiet++;
  try {
  // the three as files read back, so that what a format does not keep exactly (a number format's
  // key, a width rounded) is the same in each and no change of anyone's
  if (!base) {
    if (!baseFile) throw new Error('nothing to merge with');
    base = modelOfFile(baseFile);
  }
  let mineModel = null;
  if (minePath) {
    still(() => doc.storeToURL('file://' + minePath, packArgs()));
    mineModel = modelOfFile(minePath);
  }
  const theirs = desktop.loadComponentFromURL('file://' + path, '_blank', 0, [pv('Hidden', true), pv('ReadOnly', true), pv('MacroExecutionMode', short(css.document.MacroExecMode.NEVER_EXECUTE))]);
  if (!theirs) throw new Error('LibreOffice cannot read their version');
  let r;
  try {
    r = OM.merge(doc, theirs, base, mineModel, asUser);
  } finally {
    try { theirs.close(true); } catch (e) { try { theirs.dispose(); } catch (e2) { /* gone */ } }
  }
  base = r.model;
  // nothing was changed here: the document is the file again
  if (!wasModified) { try { doc.setModified(false); } catch (e) { /* read only */ } }
  rev++;
  // what came in is no change of the person's (live cells)
  cellsStart();
  return { stats: r.stats, modified: safeModified(), mine: wasModified, before };
  } finally { quiet--; }
}

/* no changes here, and theirs could not be merged: their file in this window, the view kept */
function reload(path) {
  const ctrl = doc.getCurrentController();
  let view = null;
  try { view = ctrl.getViewData(); } catch (e) { view = null; }
  try { doc.setModified(false); } catch (e) { /* fine */ }
  // its macros as the person said when it was opened
  const args = [pv('MacroExecutionMode', short(macroMode === null ? css.document.MacroExecMode.USE_CONFIG : macroMode)), ...asking()];
  const nd = frame.loadComponentFromURL('file://' + path, '_self', 0, args);
  if (!nd) throw new Error('LibreOffice cannot open their version');
  doc = nd;
  watch(doc);
  try { if (view) doc.getCurrentController().restoreViewData(view); } catch (e) { /* as it opens */ }
  // a new view: LibreOffice's bars as the page has them, the states listened to again
  try { bars(menus); } catch (e) { /* fine */ }
  if (watchList.length) { try { watchState(); } catch (e) { console.warn('office: states', msgOf(e)); } }
  // their file is the base now (the page keeps it); its model when a merge needs it
  baseFile = path;
  base = null;
  rev++;
  cellsStart();
  return { kind: OM.kindOf(doc) };
}

/* ---- live cells (Round 35): a spreadsheet's cells as the person changes them go to the others
   with the file open at once, and theirs come into this document as they come. LibreOffice cannot
   tell zetajs which cells changed (its changes listener's event does not cross into JavaScript:
   "bad type description ChangesSet"), so after a change (the modify listener) the active sheet is
   compared with what it was (3000 × 12 cells: 58 ms). Many changed at once (rows inserted,
   deleted, sorted) is no cell's: the save carries it. ---- */
const LIVE_MAX = 200000, LIVE_SEND_MAX = 500;
let cellsOn = false, cellsT = 0;
const snaps = new Map();   // a sheet's name → {w, h, rows: its cells' formulas}
const addrOf = a => {
  const m = /^([A-Z]+)(\d+)$/.exec(String(a || '').toUpperCase());
  if (!m) return null;
  let c = 0;
  for (const ch of m[1]) c = c * 26 + ch.charCodeAt(0) - 64;
  return { c: c - 1, r: +m[2] - 1 };
};
function snapOf(sh) {
  const cur = plain(sh.createCursor());
  cur.gotoEndOfUsedArea(false);
  const a = cur.getRangeAddress(), w = a.EndColumn + 1, h = a.EndRow + 1;
  if (w * h > LIVE_MAX) return null;
  const rows = plain(sh.getCellRangeByPosition(0, 0, w - 1, h - 1)).getFormulaArray();
  return { w, h, rows: Array.from(rows, r => Array.from(r)) };
}
// the document as it is now: nothing of it is the person's change
function cellsStart() {
  clearTimeout(cellsT);
  snaps.clear();
  cellsOn = kind === 'sheet';
  if (!cellsOn) return;
  try {
    const sheets = plain(doc.getSheets());
    let total = 0;
    for (const n of sheets.getElementNames()) {
      const sn = snapOf(plain(sheets.getByName(n)));
      if (sn) { total += sn.w * sn.h; if (total > LIVE_MAX) break; snaps.set(n, sn); }
    }
  } catch (e) { console.warn('office: live cells', msgOf(e)); }
}
function cellsChanged() {
  if (!cellsOn || quiet) return;
  clearTimeout(cellsT);
  cellsT = setTimeout(cellsDiff, 120);
}
function cellsDiff() {
  if (!cellsOn || !doc || quiet) return [];
  let sh;
  try { sh = plain(doc.getCurrentController().getActiveSheet()); } catch (e) { return []; }
  const name = sh.getName(), old = snaps.get(name);
  let now;
  try { now = snapOf(sh); } catch (e) { return []; }
  if (now) snaps.set(name, now); else snaps.delete(name);
  if (!old || !now) return [];
  const changed = [];
  for (let r = 0, H = Math.max(old.h, now.h), W = Math.max(old.w, now.w); r < H; r++) {
    const a = old.rows[r] || [], b = now.rows[r] || [];
    for (let c = 0; c < W; c++) {
      if ((a[c] || '') === (b[c] || '')) continue;
      changed.push([r, c]);
      if (changed.length > LIVE_SEND_MAX) { post({ cmd: 'cells', moved: true, sheet: name }); return []; }
    }
  }
  if (!changed.length) return [];
  const cells = changed.map(([r, c]) => cellOut(sh, name, r, c, now));
  post({ cmd: 'cells', cells });
  return cells.map(o => o.s + '!' + o.c);
}
// a cell as it goes to the others: a formula, a number, a text, or empty; t: as it shows
function cellOut(sh, name, r, c, snap) {
  const f = (snap.rows[r] || [])[c] || '';
  const range = plain(sh.getCellRangeByPosition(c, r, c, r));
  const v = range.getDataArray()[0][0];
  const o = { s: name, c: colName(c) + (r + 1), t: plain(sh.getCellByPosition(c, r)).getString() };
  if (f.startsWith('=')) o.f = f;
  else if (typeof v === 'number') o.v = v;
  else if (v !== '' && v !== undefined && v !== null) o.x = String(v);
  else o.e = 1;
  return o;
}
// the others' cells into this document: not the person's change (nor in their undo), the
// document's "modified" as it was
function applyCells(list) {
  // what the person changed meanwhile goes out first, and stays: it is the later change
  clearTimeout(cellsT);
  const mineNow = new Set(cellsDiff());
  const skipped = [];
  const was = safeModified();
  let um = null;
  try { um = plain(doc.getUndoManager()); um.lock(); } catch (e) { um = null; }
  let n = 0;
  try {
    still(() => {
      for (const o of list || []) {
        if (mineNow.has(o.s + '!' + o.c)) { skipped.push(o.s + '!' + o.c); continue; }
        let sh;
        try { sh = plain(doc.getSheets().getByName(o.s)); } catch (e) { continue; }
        const at = addrOf(o.c);
        if (!at) continue;
        const cell = plain(sh.getCellByPosition(at.c, at.r));
        if (o.f !== undefined) cell.setFormula(String(o.f));
        else if (o.v !== undefined) cell.setValue(+o.v);
        else if (o.x !== undefined) cell.setString(String(o.x));
        else plain(sh.getCellRangeByPosition(at.c, at.r, at.c, at.r)).clearContents(1 | 2 | 4 | 16);
        n++;
        const sn = snaps.get(o.s);
        if (sn) {
          while (sn.rows.length <= at.r) sn.rows.push([]);
          sn.rows[at.r][at.c] = cell.getFormula();
          sn.h = Math.max(sn.h, at.r + 1);
          sn.w = Math.max(sn.w, at.c + 1);
        }
      }
    });
  } finally { try { if (um) um.unlock(); } catch (e) { /* fine */ } }
  if (!was) { try { doc.setModified(false); } catch (e) { /* read only */ } }
  return { n, skipped, modified: safeModified() };
}
// the person goes to a cell (a clash, a comment): selected
function gotoCell(sheet, cell) {
  const sh = plain(doc.getSheets().getByName(sheet));
  const ctrl = doc.getCurrentController();
  ctrl.setActiveSheet(sh);
  ctrl.select(sh.getCellRangeByName(cell));
  return {};
}

/* Round 36: LibreOffice where osada's look of the file was (office_look.js): a sheet, its first row
   and column in sight, the cell; a text as far down as the look was, at its zoom */
function putAt(s) {
  const ctrl = doc.getCurrentController();
  const out = {};
  if (s.kind === 'sheet' && kind === 'sheet') {
    try { const sheets = plain(doc.getSheets()); if (s.sheet && sheets.hasByName(s.sheet)) ctrl.setActiveSheet(plain(sheets.getByName(s.sheet))); } catch (e) { out.sheet = msgOf(e); }
    // the cursor (only if the look moved it: a select marks the cell, Calc's cursor alone does not)
    try {
      const a = plain(ctrl.getSelection()).getCellAddress();
      if (s.cur && (Number(a.Column) !== s.cur.c || Number(a.Row) !== s.cur.r)) {
        const nm = plain(plain(ctrl.getActiveSheet()).getCellByPosition(s.cur.c, s.cur.r)).getPropertyValue('AbsoluteName');
        uno('.uno:GoToCell', [['ToPoint', String(nm).replace(/\$/g, '').replace(/^.*\./, '')]]);
      }
    } catch (e) { out.cur = msgOf(e); }
    try { if (s.first) { ctrl.setFirstVisibleColumn(s.first.c); ctrl.setFirstVisibleRow(s.first.r); } } catch (e) { out.first = msgOf(e); }
  } else if ((s.kind === 'slides' || s.kind === 'draw') && kind === s.kind) {
    // Round 37: the page the look shows, at its zoom and place
    try { const pages = plain(doc.getDrawPages()); if (s.page < Number(pages.getCount())) ctrl.setCurrentPage(plain(pages.getByIndex(s.page))); } catch (e) { out.page = msgOf(e); }
    try {
      ctrl.setPropertyValue('ZoomType', short(css.view.DocumentZoomType.BY_VALUE));
      ctrl.setPropertyValue('ZoomValue', short(s.zoom));
      ctrl.setPropertyValue('ViewOffset', new css.awt.Point({ X: s.x, Y: s.y }));
    } catch (e) { out.zoom = msgOf(e); }
    try { const v = ctrl.getPropertyValue('VisibleArea'); out.vis = [v.X, v.Y, v.Width, v.Height].map(Number); out.z = Number(ctrl.getPropertyValue('ZoomValue')); } catch (e) { /* fine */ }
  } else if (s.kind === 'text' && kind === 'text') {
    try {
      const vd = String(ctrl.getViewData()).split(';');
      // Writer's view data: cursor x;y;zoom;visible left;top;right;bottom;...
      if (vd.length >= 7 && +vd[2] === s.zoom) {
        const h = +vd[6] - +vd[4];
        vd[4] = String(Math.round(s.top * 15 * 100 / s.zoom));
        vd[6] = String(+vd[4] + h);
        ctrl.restoreViewData(vd.join(';'));
      } else out.text = 'view data ' + vd.slice(0, 7).join(';');
    } catch (e) { out.text = msgOf(e); }
  }
  return out;
}

/* Round 34: a view of a file nobody has open here (osada's file page makes them for a folder's
   files that have none): read hidden, its macros never run, exported as the page's render() does
   (text, presentations, drawings: a PDF with the comments as notes; spreadsheets: LibreOffice's
   web page), its comments listed, closed again */
const VIEW_PDF = { text: 'writer_pdf_Export', slides: 'impress_pdf_Export', draw: 'draw_pdf_Export' };
let viewSettings = false;
function makeView(path, out) {
  if (!viewSettings) { viewSettings = true; settings(null, null); }
  const d = desktop.loadComponentFromURL('file://' + path, '_blank', 0, [pv('Hidden', true), pv('ReadOnly', true), pv('MacroExecutionMode', short(css.document.MacroExecMode.NEVER_EXECUTE))]);
  if (!d) throw new Error('it is no document LibreOffice knows');
  try {
    const k = OM.kindOf(d);
    if (k !== 'sheet' && !VIEW_PDF[k]) throw new Error('no view of this kind of document (' + k + ')');
    const sheet = k === 'sheet', part = sheet ? 'html' : 'pdf', to = out + '.' + part;
    const args = [pv('Overwrite', true), pv('FilterName', sheet ? 'HTML (StarCalc)' : VIEW_PDF[k])];
    if (!sheet) args.push(pv('FilterOptions', JSON.stringify({ ExportNotes: { type: 'boolean', value: 'true' } })));
    d.storeToURL('file://' + to, args);
    let list = null;
    try { list = OC.list(d, k); } catch (e) { console.warn('office: a view\'s comments', msgOf(e)); }
    // Round 36: a spreadsheet not in ODS also as LibreOffice's ODS: what osada's look of it reads
    let ods = null;
    if (sheet && !/\.ods$/i.test(path)) {
      try { d.storeToURL('file://' + out + '.ods', [pv('Overwrite', true), pv('FilterName', 'calc8')]); ods = out + '.ods'; } catch (e) { console.warn('office: a view\'s ODS', msgOf(e)); }
    }
    return { kind: k, part, to, list, ods };
  } finally {
    try { d.close(true); } catch (e) { try { d.dispose(); } catch (e2) { /* gone */ } }
  }
}

/* comments (Round 32, office_comments.js): the document's, for the view; the waiting ones from
   osada's file page into it (their keys here, for answers to them: op id → key) */
const madeKeys = new Map();
function comments() { return { list: OC.list(doc, kind) }; }
function applyComments(ops) {
  if (!Array.isArray(ops) || !ops.length) return { done: [], failed: [] };
  const um = doc.getUndoManager ? doc.getUndoManager() : null;
  if (um) um.enterUndoContext('comments from osada');
  try { return OC.apply(doc, kind, ops, madeKeys, asUser); } finally { if (um) um.leaveUndoContext(); }
}

/* ---- osada's own bars around LibreOffice's document (Round 33): LibreOffice's menus, toolbars
   and status bar are hidden; the page's buttons are LibreOffice's commands (uno), and the state of
   each one the page shows (bold, the font, the paragraph's style, the page, undo) comes back as it
   changes: a listener per command, which LibreOffice calls only when that state changes (31 calls
   while 30 keys were typed with 26 listened to: nothing to notice) ---- */
let parser = null;
function urlOf(command) {
  if (!parser) parser = css.util.URLTransformer.create(ctx);
  // zeta.js gives an inout argument as {val} (uno() before Round 33 gave the URL itself: it threw,
  // and the page's commands never ran)
  const box = { val: new css.util.URL({ Complete: command }) };
  parser.parseStrict(box);
  return box.val;
}
// an argument from the page: [name, value, its UNO type when a number is not a double]
const ARG_TYPES = new Set(['float', 'long', 'short', 'double', 'hyper', 'byte']);
const argOf = a => pv(a[0], a[2] && ARG_TYPES.has(a[2]) ? new zetajs.Any(zetajs.type[a[2]], a[1]) : a[1]);
/* LibreOffice's own dispatch, for the page's buttons; through the frame, so that Save and the
   others that are the page's come back to it (intercept) */
function uno(command, args) {
  const u = urlOf(command);
  const d = frame.queryDispatch(u, '', 0);
  if (!d) throw new Error(command + ': not here');
  d.dispatch(u, Array.isArray(args) ? args.map(argOf) : []);
  return {};
}
/* a state as the page can take it: plain values, an Any's value, property values as {name: value} */
function jsonOf(v, depth) {
  if (v === undefined || v === null) return null;
  const t = typeof v;
  if (t === 'boolean' || t === 'number' || t === 'string') return v;
  if (t === 'bigint') return Number(v);
  if (depth > 3 || t !== 'object') return null;
  if (Array.isArray(v)) {
    if (v.length && v.every(x => x && typeof x === 'object' && 'Name' in x && 'Value' in x)) {
      const o = {};
      for (const x of v) o[x.Name] = jsonOf(x.Value, depth + 1);
      return o;
    }
    return v.map(x => jsonOf(x, depth + 1));
  }
  if ('val' in v && 'type' in v) return jsonOf(v.val, depth + 1);
  const o = {};
  for (const k of Object.keys(v)) {
    const x = v[k];
    if (x === null || ['boolean', 'number', 'string', 'bigint'].includes(typeof x)) o[k] = jsonOf(x, depth + 1);
  }
  return o;
}
function stateOf(any) {
  let v;
  try { v = zetajs.fromAny(any); } catch (e) { v = any; }
  try { return jsonOf(v, 0); } catch (e) { return null; }
}
let watched = [], watchList = [];
function unwatch() {
  for (const w of watched) { try { w.d.removeStatusListener(w.L, w.u); } catch (e) { /* gone with its view */ } }
  watched = [];
}
function watchState(cmds) {
  unwatch();
  if (Array.isArray(cmds)) watchList = cmds.filter(c => typeof c === 'string' && c.startsWith('.uno:')).slice(0, 150);
  for (const c of watchList) {
    let u = null, d = null;
    try { u = urlOf(c); d = frame.queryDispatch(u, '', 0); } catch (e) { d = null; }
    // not a command of this kind of document: the page hides its button
    if (!d) { post({ cmd: 'state', c, on: false, v: null, none: true }); continue; }
    const L = zetajs.unoObject([css.frame.XStatusListener], {
      statusChanged(e) {
        let on = true;
        try { on = !!e.IsEnabled; } catch (x) { /* enabled */ }
        post({ cmd: 'state', c, on, v: stateOf(e.State) });
      },
      disposing() {},
    });
    try { d.addStatusListener(L, u); watched.push({ d, u, L }); } catch (e) { console.warn('office: the state of', c, msgOf(e)); }
  }
  return { n: watched.length };
}
/* LibreOffice's own bars: none (osada's are the page's), or its menus alone (everything osada's bar
   has not: the person asked for them) */
let menus = false;
function bars(m) {
  menus = !!m;
  // Round 36: Writer's rulers with its menus only (an editable text shows them, a read-only one not:
  // osada's look of a text has none)
  if (kind === 'text') { try { plain(doc.getCurrentController().getViewSettings()).setPropertyValue('ShowRulers', menus); } catch (e) { /* as it is */ } }
  const lm = plain(frame.getPropertyValue('LayoutManager'));
  if (!menus) { lm.setVisible(false); return { menus }; }
  lm.setVisible(true);
  for (const e of lm.getElements()) {
    let u = '';
    try { u = plain(e).ResourceURL; } catch (x) { continue; }
    if (!u.includes('/menubar/')) { try { lm.hideElement(u); } catch (x) { /* fine */ } }
  }
  try { lm.showElement('private:resource/menubar/menubar'); } catch (x) { /* fine */ }
  return { menus };
}
/* the fonts there are (the engine's: Liberation, Carlito, Caladea, ...), and the paragraph styles a
   text offers: the usual ones and those it uses, by the names LibreOffice shows */
function fonts() {
  const names = new Set();
  try { for (const f of frame.getContainerWindow().getFontDescriptors()) if (f.Name && !f.Name.startsWith('Open')) names.add(f.Name); } catch (e) { console.warn('office: fonts', msgOf(e)); }
  return { fonts: [...names].sort((a, b) => a.localeCompare(b)) };
}
const USUAL_STYLES = ['Standard', 'Text body', 'Title', 'Subtitle', 'Heading 1', 'Heading 2', 'Heading 3', 'Heading 4', 'Quotations', 'Preformatted Text', 'List Bullet', 'List Number'];
function styles() {
  const out = [];
  if (kind !== 'text') return { styles: out };
  try {
    const fam = plain(plain(doc.getStyleFamilies()).getByName('ParagraphStyles'));
    const seen = new Set();
    const add = (n, used) => {
      if (seen.has(n) || !fam.hasByName(n)) return;
      seen.add(n);
      const st = plain(fam.getByName(n));
      let display = n;
      try { display = plain(st.getPropertyValue('DisplayName')) || n; } catch (e) { /* its name */ }
      out.push({ name: n, display, used });
    };
    USUAL_STYLES.forEach(n => add(n, false));
    for (const n of fam.getElementNames()) {
      let used = false;
      try { used = plain(fam.getByName(n)).isInUse(); } catch (e) { /* not */ }
      if (used) add(n, true);
    }
  } catch (e) { console.warn('office: styles', msgOf(e)); }
  return { styles: out };
}
/* a picture the page wrote into LibreOffice's files, in the document where the cursor is */
function insertPicture(path) { uno('.uno:InsertGraphic', [['FileName', 'file://' + path], ['AsLink', false]]); return {}; }

function handle(d) {
  switch (d.cmd) {
    case 'open': testing = !!d.test; return open(d.url, d.ro, d.user, d.macros, d.look, d.base);
    case 'eval': if (!testing) throw new Error('not here'); return { value: (0, eval)(d.code) };
    case 'state': return d.place ? { modified: safeModified(), rev, busy: busy(), kind, place: place() } : { modified: safeModified(), rev, busy: busy(), kind };
    case 'pack': return pack(d.to);
    case 'saved': return saved(d.rev, d.base);
    case 'export': return exportAs(d.to, d.filter, d.options);
    case 'merge': return merge(d.path, d.mine);
    case 'reload': return reload(d.path);
    case 'base': baseFile = d.path; if (!d.keep) base = null; return {};
    case 'modified': try { doc.setModified(true); } catch (e) { /* fine */ } return {};
    case 'uno': return uno(d.command, d.args);
    case 'watch': return watchState(d.cmds);
    case 'bars': return bars(d.menus);
    case 'fonts': return fonts();
    case 'styles': return styles();
    case 'picture': return insertPicture(d.path);
    case 'comments': return comments();
    case 'applyComments': return applyComments(d.ops);
    case 'showComment': return { shown: OC.show(doc, kind, d.key) };
    case 'focus': try { frame.getContainerWindow().setFocus(); } catch (e) { /* fine */ } return {};
    case 'makeView': return makeView(d.path, d.out);
    case 'applyCells': return applyCells(d.cells);
    case 'gotoCell': return gotoCell(d.sheet, d.cell);
    case 'putAt': return putAt(d.state || {});
    case 'openHere': testing = !!d.test; return openHere(d.url, d.ro, d.user, d.macros, d.look, d.base);
    default: throw new Error('unknown command ' + d.cmd);
  }
}

function start() {
  ctx = zetajs.getUnoComponentContext();
  desktop = css.frame.Desktop.create(ctx);
  OM.init(zetajs, ctx);
  OC.init(zetajs);
  zetajs.mainPort.onmessage = e => {
    const d = e.data;
    let answer;
    try { answer = Object.assign({ id: d.id, ok: true }, handle(d)); } catch (err) {
      console.warn('office:', d.cmd, err);
      answer = { id: d.id, ok: false, error: msgOf(err) };
    }
    if (d.id !== undefined) post(answer);
  };
  post({ cmd: 'thr_running' });
}

Module.zetajs.then(z => {
  zetajs = z;
  css = z.uno.com.sun.star;
  start();
});
