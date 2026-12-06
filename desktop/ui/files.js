/* osada desktop (Round 40): the open files window */
'use strict';
(() => {
  const A = window.osadaApp.open;
  const $ = id => document.getElementById(id);
  const el = (tag, props, ...kids) => { const e = Object.assign(document.createElement(tag), props || {}); e.append(...kids.filter(k => k != null)); return e; };
  const clock = t => new Date(t).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  const button = (text, title, fn) => { const b = el('button', { type: 'button', textContent: text, title: title || '' }); b.addEventListener('click', fn); return b; };

  function state(f) {
    if (f.mode === 'read') return ['read only', 'dim'];
    if (f.error) return [f.error, 'bad'];
    if (f.lost) return [`your saves go to ${f.copyName || 'a copy'}`, 'bad'];
    if (f.savedAt) return [`saved to osada at ${clock(f.savedAt)}`, 'ok'];
    if (f.unknown) return ['osada cannot tell when it is closed: press done then', 'dim'];
    return ['open, locked on osada', 'dim'];
  }

  function show(list) {
    const rows = list.map(f => {
      const [s, cls] = state(f);
      return el('tr', {},
        el('td', {}, el('b', { textContent: f.name }), el('div', { className: 'dim', textContent: f.path })),
        el('td', { className: 'dim', textContent: f.appName || '' }),
        el('td', { className: cls, textContent: s }),
        el('td', { className: 'act' },
          button('again', 'open it in the program again', () => A.again(f.id)),
          button('folder', 'the copy on this computer', () => A.show(f.id)),
          button('done', f.mode === 'read' ? 'close it here' : 'the last save up, and the lock ended', () => A.done(f.id))));
    });
    $('list').replaceChildren(...(rows.length ? rows : [el('tr', {}, el('td', { className: 'dim', textContent: 'Nothing of osada\'s is open in a program on this computer.' }))]));
  }

  $('osada').addEventListener('click', () => A.osada());
  $('settings').addEventListener('click', () => A.settings());
  A.onChange(show);
  A.list().then(show);
})();
