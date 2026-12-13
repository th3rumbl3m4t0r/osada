/* osada desktop (Round 40): the settings window */
'use strict';
(async () => {
  const S = window.osadaApp.settings;
  const $ = id => document.getElementById(id);
  const el = (tag, props, ...kids) => { const e = Object.assign(document.createElement(tag), props || {}); e.append(...kids.filter(k => k != null)); return e; };
  const say = (t, cls) => { $('msg').textContent = t || ''; $('msg').className = cls || 'dim'; };
  const GROUPS = [
    ['documents', ['odt', 'docx', 'doc', 'rtf', 'ott', 'dotx']],
    ['spreadsheets', ['ods', 'xlsx', 'xls', 'xlsm', 'csv']],
    ['presentations', ['odp', 'pptx', 'ppt']],
    ['drawings', ['odg']],
    ['PDF', ['pdf']],
    ['text', ['txt', 'md']],
    ['pictures', ['png', 'jpg', 'jpeg', 'gif', 'webp', 'svg']],
  ];
  let cfg = await S.get();

  function valueOf(c) { return !c ? '' : c.how === 'program' ? 'program:' + c.app : c.how; }

  async function typeRow(ext) {
    const t = await S.apps(ext);
    const sel = el('select', {});
    // Round 46: nothing set is osada's default, not "ask" (which it said, and was not)
    // the documents, spreadsheets and presentations osada's office edits (app.js KINDS doc, sheet, slides)
    const office = /^(od[tsgp]|ot[tsgp]|docx?|docm|dotx?|dotm|xlsx?|xlsm|xltx?|xltm|pptx?|pptm|potx?|potm|ppsx?|ppsm)$/.test(ext);
    sel.append(el('option', { value: '', textContent: office ? 'default: in osada\'s office' : 'default: osada\'s page' }),
      el('option', { value: 'ask', textContent: 'ask each time' }), el('option', { value: 'osada', textContent: 'in osada' }));
    for (const a of t.apps) sel.append(el('option', { value: 'program:' + a.id, textContent: 'in ' + a.name }));
    sel.append(el('option', { value: 'system', textContent: 'as the system does' + (t.def ? ` (${t.def.name})` : '') }));
    const cur = valueOf(cfg.types[ext]);
    if (cur.startsWith('program:') && ![...sel.options].some(o => o.value === cur)) {
      sel.append(el('option', { value: cur, textContent: `in ${cfg.types[ext].appName || cfg.types[ext].app} (no longer here)` }));
    }
    sel.value = cur;
    sel.addEventListener('change', async () => {
      const v = sel.value;
      const choice = !v ? null : v.startsWith('program:') ? { how: 'program', app: v.slice(8) } : { how: v };
      try { await S.type(ext, choice); cfg = await S.get(); say(`.${ext} files: ${sel.options[sel.selectedIndex].textContent}`, 'ok'); } catch (e) { say(e.message, 'bad'); }
    });
    return el('tr', {}, el('td', { textContent: '.' + ext }), el('td', { className: 'dim', textContent: t.mime }), el('td', {}, sel));
  }

  async function types() {
    const rows = [];
    const shown = new Set();
    for (const [g, exts] of GROUPS) {
      rows.push(el('tr', { className: 'group' }, el('td', { colSpan: 3, textContent: g })));
      for (const x of exts) { shown.add(x); rows.push(await typeRow(x)); }
    }
    const more = Object.keys(cfg.types).filter(x => !shown.has(x)).sort();
    if (more.length) {
      rows.push(el('tr', { className: 'group' }, el('td', { colSpan: 3, textContent: 'others' })));
      for (const x of more) rows.push(await typeRow(x));
    }
    $('types').replaceChildren(...rows);
  }

  function singles() {
    const rows = cfg.files.map(f => el('tr', {},
      el('td', {}, el('b', { textContent: f.name }), el('div', { className: 'dim', textContent: f.path })),
      el('td', { textContent: f.how === 'program' ? 'in ' + (f.appName || 'a program') : f.how === 'osada' ? 'in osada' : 'as the system does' }),
      el('td', { className: 'act' }, Object.assign(el('button', { type: 'button', textContent: 'forget' }), {
        onclick: async () => { await S.forget(f.key); cfg = await S.get(); singles(); },
      }))));
    $('files').replaceChildren(...(rows.length ? rows : [el('tr', {}, el('td', { className: 'dim', textContent: 'None: files open as their type says. "always for this file" when opening one sets it.' }))]));
  }

  function top() {
    $('url').value = cfg.server || '';
    $('who').textContent = cfg.paired ? `paired as ${cfg.user} (a desktop password of its own, "osada desktop on ${cfg.host}" in osada's settings)` : 'not paired yet: sign in to osada in the app\'s window, and it pairs itself';
    $('filesOn').checked = cfg.filesOn;
    $('filesOn').disabled = !cfg.paired;
    $('furi').textContent = cfg.filesUri || '(pair first)';
    $('auto').checked = cfg.autostart;
    $('ver').textContent = `osada desktop ${cfg.version}`;
  }

  $('srv').addEventListener('submit', async e => {
    e.preventDefault();
    const r = await S.server($('url').value.trim());
    if (r && r.error) say(r.error, 'bad'); else { cfg = await S.get(); top(); say('signing in to it in the osada window', 'ok'); }
  });
  $('unpair').addEventListener('click', async () => { await S.unpair(); cfg = await S.get(); top(); say('open the osada window: this computer pairs itself again once you are signed in', 'ok'); });
  $('filesOn').addEventListener('change', async () => {
    const on = $('filesOn').checked;
    say(on ? 'adding osada to Files…' : 'taking osada out of Files…');
    try { const r = await S.files(on); say(on ? `in Files: ${r.uri}` : 'not in Files any more', 'ok'); } catch (e) { $('filesOn').checked = !on; say(e.message, 'bad'); }
  });
  $('auto').addEventListener('change', async () => { try { await S.autostart($('auto').checked); } catch (e) { say(e.message, 'bad'); } });
  $('addtype').addEventListener('submit', async e => {
    e.preventDefault();
    const x = $('newext').value.trim().toLowerCase().replace(/^\./, '');
    if (!/^[a-z0-9_+-]{1,12}$/.test(x)) { say('a type is its file name ending, e.g. key', 'bad'); return; }
    try { await S.type(x, { how: 'system' }); cfg = await S.get(); $('newext').value = ''; await types(); } catch (err) { say(err.message, 'bad'); }
  });
  /* Round 57: synced folders (osada-sync) */
  const sayS = (t, cls) => { $('syncMsg').textContent = t || ''; $('syncMsg').className = cls || 'dim'; };
  let busy = false;
  async function work(what, f) {
    if (busy) return;
    busy = true;
    document.querySelectorAll('#sync button, #sync input').forEach(b => { b.disabled = true; });
    sayS(what + '…');
    try { const r = await f(); sayS(typeof r === 'string' && r.trim() ? r.trim().split('\n').pop() : 'done', 'ok'); } catch (e) { sayS(String(e.message || e).replace(/^Error invoking remote method '[^']+': (Error: )?/, ''), 'bad'); }
    busy = false;
    await syncShow();
  }
  async function syncShow() {
    let st;
    try { st = await S.sync(); } catch (e) { st = { installed: false, error: e.message }; }
    const bare = u => String(u || '').trim().replace(/\/+$/, '');
    const mine = st.configured && bare(st.server) === bare(st.osada) && (!st.osadaUser || st.user === st.osadaUser);
    const other = st.configured && !mine;
    const state = $('syncState');
    const show = (id, on) => { $(id).hidden = !on; $(id).style.display = on ? '' : 'none'; };
    document.querySelectorAll('#sync button, #sync input').forEach(b => { b.disabled = false; });
    if (!st.installed) {
      state.className = 'dim';
      state.replaceChildren(el('b', { textContent: 'osada-sync is not on this computer. ' }),
        el('span', { textContent: 'Install it (as root): ' }),
        el('code', { textContent: st.platform === 'freebsd' ? 'pkg install osada-sync' : 'dnf install osada-sync   (or apt-get install osada-sync)' }),
        el('span', { textContent: ', then open these settings again.' }));
      ['syncSetupRow', 'syncAddForm', 'syncSvcRow', 'syncRc'].forEach(id => show(id, false));
      $('syncPairs').replaceChildren();
      $('syncNow').disabled = true;
      return;
    }
    state.className = 'dim';
    state.textContent = !st.configured ? `osada-sync ${st.version || ''}: not set up yet.`
      : other ? `osada-sync syncs with ${st.user} at ${st.server}, not this osada: stop syncing its folders below, then set it up for this one.`
      : `osada-sync ${st.version}: ${st.user} at ${st.server}, every ${st.interval} s.` + (st.error ? ` (${st.error})` : '');
    show('syncSetupRow', !mine);
    $('syncSetup').disabled = other && st.pairs.length > 0;
    show('syncAddForm', mine);
    const rows = (st.pairs || []).map(p => el('tr', {},
      el('td', {}, el('b', { textContent: p.local }), el('div', { className: 'dim', textContent: '⇄ ' + p.remote })),
      el('td', { className: p.error ? 'bad' : 'dim', textContent: p.error ? 'problem: ' + p.error : p.last_pass ? `${p.last_pass}: ${p.last}` : 'not synced yet' }),
      el('td', { className: 'act' }, Object.assign(el('button', { type: 'button', textContent: 'stop syncing' }), {
        onclick: () => work('stopping', () => S.syncRemove(p.local)),
        title: 'nothing is deleted, here or in osada',
      }))));
    $('syncPairs').replaceChildren(...(rows.length ? rows : mine ? [el('tr', {}, el('td', { className: 'dim', textContent: 'No folders yet: choose one below and where it goes in osada.' }))] : []));
    const svc = st.service || { kind: 'none' };
    show('syncSvcRow', mine && svc.kind === 'systemd');
    $('syncSvc').checked = !!svc.on;
    const rc = $('syncRc');
    if (mine && svc.kind !== 'systemd') {
      rc.textContent = (svc.running ? 'osada-sync is running.' : 'osada-sync is not running in the background.') + (svc.kind === 'rc'
        ? `\nTo have it run from the start, as root:\n  sysrc osada_sync_enable=YES osada_sync_user=${st.localUser}\n  service osada_sync start`
        : `\n${svc.why ? svc.why + ': ' : ''}run "osada-sync run" from the session's start, or "sync now" here.`);
      show('syncRc', true);
    } else show('syncRc', false);
    $('syncNow').disabled = !mine || !(st.pairs || []).length;
  }
  $('syncSetup').addEventListener('click', () => work('making a WebDAV password for osada-sync and signing it in', () => S.syncSetup()));
  $('syncPick').addEventListener('click', async () => {
    const d = await S.syncPick();
    if (d) { $('syncLocal').value = d; if (!$('syncRemote').value) $('syncRemote').value = 'Home/' + d.split('/').filter(Boolean).pop(); }
  });
  $('syncLocal').addEventListener('change', () => { const d = $('syncLocal').value.trim(); if (d && !$('syncRemote').value) $('syncRemote').value = 'Home/' + d.split('/').filter(Boolean).pop(); });
  $('syncAddForm').addEventListener('submit', e => {
    e.preventDefault();
    const local = $('syncLocal').value.trim(), rem = $('syncRemote').value.trim();
    if (!local.startsWith('/')) { sayS('a folder here, from / (choose… finds one)', 'bad'); return; }
    if (!/^[^/]+\/./.test(rem)) { sayS('in osada: a place and a folder, e.g. Home/KeePass', 'bad'); return; }
    work('syncing it the first time', async () => { const r = await S.syncAdd(local, rem); $('syncLocal').value = ''; $('syncRemote').value = ''; return r; });
  });
  $('syncSvc').addEventListener('change', () => { const on = $('syncSvc').checked; work(on ? 'starting the service' : 'stopping the service', () => S.syncService(on)); });
  $('syncNow').addEventListener('click', () => work('syncing', () => S.syncOnce()));

  top();
  singles();
  syncShow();
  await types();
})();
