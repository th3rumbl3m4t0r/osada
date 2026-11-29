/* osada desktop's start page (Round 28) */
'use strict';
(async () => {
  const $ = id => document.getElementById(id);
  const cfg = await window.osadaStart.config();
  $('url').value = cfg.server || '';
  $('srv').addEventListener('submit', async e => {
    e.preventDefault();
    $('err').textContent = '';
    const r = await window.osadaStart.server($('url').value.trim());
    if (r && r.error) $('err').textContent = r.error;
  });
  $('pick').addEventListener('click', () => window.osadaStart.pick());
  for (const p of cfg.recent || []) {
    const a = document.createElement('a');
    a.textContent = p.split('/').pop();
    a.addEventListener('click', () => window.osadaStart.open(p));
    const where = document.createElement('span');
    where.className = 'where';
    where.textContent = p.slice(0, p.lastIndexOf('/')) || '/';
    const li = document.createElement('li');
    li.append(a, where);
    $('recent').append(li);
  }
  if (!(cfg.recent || []).length) $('recent').innerHTML = '<li class="dim">none yet</li>';
  if (!cfg.server) $('url').focus();
})();
