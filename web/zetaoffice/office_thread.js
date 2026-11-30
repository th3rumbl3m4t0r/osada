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
    const parts = String(user.name).trim().split(/\s+/);
    setConfig('/org.openoffice.UserProfile/Data', { givenname: parts.slice(0, -1).join(' ') || parts[0], sn: parts.length > 1 ? parts[parts.length - 1] : '', initials: parts.map(p => p[0]).join('').slice(0, 4), mail: user.mail || '' });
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
    modified() { if (quiet) return; rev++; post({ cmd: 'modified', on: safeModified(), rev }); },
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
  baseFile = basePath || '';
  base = null;
  rev = 0; packedRev = -1;
  return { kind, filter };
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
    r = OM.merge(doc, theirs, base, mineModel);
  } finally {
    try { theirs.close(true); } catch (e) { try { theirs.dispose(); } catch (e2) { /* gone */ } }
  }
  base = r.model;
  // nothing was changed here: the document is the file again
  if (!wasModified) { try { doc.setModified(false); } catch (e) { /* read only */ } }
  rev++;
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
  // their file is the base now (the page keeps it); its model when a merge needs it
  baseFile = path;
  base = null;
  rev++;
  return { kind: OM.kindOf(doc) };
}

/* LibreOffice's own dispatch, for the page's buttons (undo, find, ...) */
function uno(command) {
  const ctrl = doc.getCurrentController();
  const url = new css.util.URL({ Complete: command });
  const parser = css.util.URLTransformer.create(ctx);
  const parsed = parser.parseStrict(url);
  const u = Array.isArray(parsed) ? parsed[1] : url;
  const d = ctrl.queryDispatch(u, '_self', 0);
  if (d) d.dispatch(u, []);
  return {};
}

function handle(d) {
  switch (d.cmd) {
    case 'open': testing = !!d.test; return open(d.url, d.ro, d.user, d.macros, d.look, d.base);
    case 'eval': if (!testing) throw new Error('not here'); return { value: (0, eval)(d.code) };
    case 'state': return { modified: safeModified(), rev, busy: busy(), kind };
    case 'pack': return pack(d.to);
    case 'saved': return saved(d.rev, d.base);
    case 'export': return exportAs(d.to, d.filter, d.options);
    case 'merge': return merge(d.path, d.mine);
    case 'reload': return reload(d.path);
    case 'base': baseFile = d.path; if (!d.keep) base = null; return {};
    case 'modified': try { doc.setModified(true); } catch (e) { /* fine */ } return {};
    case 'uno': return uno(d.command);
    case 'focus': try { frame.getContainerWindow().setFocus(); } catch (e) { /* fine */ } return {};
    default: throw new Error('unknown command ' + d.cmd);
  }
}

function start() {
  ctx = zetajs.getUnoComponentContext();
  desktop = css.frame.Desktop.create(ctx);
  OM.init(zetajs, ctx);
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
