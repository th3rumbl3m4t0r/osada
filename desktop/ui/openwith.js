/* osada desktop (Round 40): the open with window */
'use strict';
(async () => {
  const A = window.osadaApp.ask;
  const $ = id => document.getElementById(id);
  const n = +new URLSearchParams(location.search).get('n');
  const d = await A.init(n);
  if (!d) { window.close(); return; }
  document.title = `open ${d.name}`;
  $('name').textContent = d.name;
  $('ext').textContent = d.ext ? '.' + d.ext : 'such';
  if (!d.ext) document.querySelector('input[name=keep][value=type]').disabled = true;
  $('d-osada').textContent = d.office
    ? 'osada\'s office (LibreOffice, as in a browser): everyone in the file at once, saving by itself'
    : 'osada\'s page of the file, and its editor where osada has one';
  const sel = $('app');
  for (const a of d.apps) sel.append(Object.assign(document.createElement('option'), { value: a.id, textContent: a.name }));
  if (!d.apps.length) {
    sel.append(Object.assign(document.createElement('option'), { value: '', textContent: `(no program here says it opens .${d.ext})` }));
    sel.disabled = true;
    document.querySelector('input[value=program]').disabled = true;
  }
  $('d-system').textContent = (d.def ? d.def.name : 'the system\'s choice for ' + d.mime) + '; locked on osada while it is open, saves going up at once';
  const cur = d.current || { how: d.office ? 'osada' : d.def ? 'system' : 'osada' };
  if (cur.app) sel.value = cur.app;
  const radio = document.querySelector(`input[name=how][value=${cur.how}]`) || document.querySelector('input[name=how][value=osada]');
  radio.checked = true;
  const mark = () => { for (const c of ['osada', 'program', 'system']) $('c-' + c).classList.toggle('on', document.querySelector(`input[name=how][value=${c}]`).checked); };
  document.querySelectorAll('input[name=how]').forEach(r => r.addEventListener('change', mark));
  sel.addEventListener('change', () => { document.querySelector('input[name=how][value=program]').checked = true; mark(); });
  mark();
  $('cancel').addEventListener('click', () => A.choose(n, null));
  $('go').addEventListener('click', () => {
    const how = document.querySelector('input[name=how]:checked').value;
    const keep = document.querySelector('input[name=keep]:checked').value;
    const o = sel.options[sel.selectedIndex];
    A.choose(n, { how, app: how === 'program' ? sel.value : '', appName: how === 'program' && o ? o.textContent : '', remember: keep });
  });
  document.addEventListener('keydown', e => { if (e.key === 'Escape') A.choose(n, null); if (e.key === 'Enter') $('go').click(); });
})();
