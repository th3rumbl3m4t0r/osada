/* osada's live events (Round 31; src/osada1/live.rs): one stream per browser for all its tabs.
   Over HTTP/1.1 a browser has six connections to a site; a stream per tab would use them up.

   One tab holds the lock "osada-live" (Web Locks) and reads the stream; it passes every event to
   the other tabs over a BroadcastChannel, which reaches osada's pages and the office's alike (the
   office's are cross-origin isolated). When that tab goes, its lock goes with it, and another tab
   takes it and connects again. A page that goes (pagehide) closes its stream at once: one kept in
   the browser's back/forward cache would hold on to its connection, and three of those leave the
   next page too few to load LibreOffice with.

   window.osadaLive.on(f): f gets {conn} whenever the stream is new or gone ({conn: null}); the page
   then tells osada which stream its editings are on (/api/edit/alive). And {event, data} for every
   editing in this browser: who (who is in the file and where), saved (written elsewhere),
   rendition (a new ready-made view); data.edit says whose. */
'use strict';
(function () {
  if (window.osadaLive) return;
  const bc = typeof BroadcastChannel === 'function' ? new BroadcastChannel('osada-live') : null;
  const subs = new Set();
  let conn = null, leading = false, stopped = false, ctl = null, heard = 0, wake = null;

  function deliver(m) {
    for (const f of subs) {
      try { f(m); } catch (e) { console.warn('live:', e); }
    }
  }
  function share(m) {
    deliver(m);
    if (bc) bc.postMessage(m);
  }
  if (bc) {
    bc.onmessage = e => {
      const m = e.data || {};
      // a tab that just came asks which stream there is
      if (m.ask) { if (leading && conn) bc.postMessage({ conn }); return; }
      if (!m.event && 'conn' in m) conn = m.conn || null;
      deliver(m);
    };
  }

  function event(block) {
    let name = 'message', data = '';
    for (const line of block.split('\n')) {
      if (line.startsWith('event:')) name = line.slice(6).trim();
      else if (line.startsWith('data:')) data += line.slice(5).trim();
    }
    if (!data) return;
    let d;
    try { d = JSON.parse(data); } catch (e) { return; }
    if (name === 'hello') { conn = d.conn || null; share({ conn }); return; }
    share({ event: name, data: d });
  }

  /* the stream, for as long as this page lives: connected again when it ends */
  async function run() {
    leading = true;
    let wait = 1000;
    while (!stopped) {
      const t0 = Date.now();
      try {
        ctl = new AbortController();
        const r = await fetch('/api/live', { credentials: 'same-origin', cache: 'no-store', headers: { 'x-shelf': '1', accept: 'text/event-stream' }, signal: ctl.signal });
        if (r.ok && r.body) {
          heard = Date.now();
          const rd = r.body.pipeThrough(new TextDecoderStream()).getReader();
          let buf = '';
          for (;;) {
            const { value, done } = await rd.read();
            if (done) break;
            heard = Date.now();
            buf += value.replace(/\r/g, '');
            let i;
            while ((i = buf.indexOf('\n\n')) >= 0) { event(buf.slice(0, i)); buf = buf.slice(i + 2); }
          }
        } else if (r.status === 401 || r.status === 403) wait = 30000;
      } catch (e) { /* offline, home away, or this page going */ }
      if (stopped) break;
      if (conn) { conn = null; share({ conn }); }
      // a stream that lasted: again at once; one that keeps failing: less and less often
      if (Date.now() - t0 > 60000) wait = 1000;
      await new Promise(ok => { wake = ok; setTimeout(ok, wait); });
      wake = null;
      wait = Math.min(wait * 2, 30000);
    }
    leading = false;
  }

  // a stream over a connection that is gone says nothing of it for minutes: osada says something
  // every 25 s
  const cut = () => { if (leading && conn && ctl) ctl.abort(); };
  setInterval(() => { if (Date.now() - heard > 65000) cut(); }, 5000);
  window.addEventListener('offline', cut);
  window.addEventListener('online', () => { if (wake) wake(); });

  // the lock is held for as long as run() runs: until this page goes
  function start() {
    stopped = false;
    if (navigator.locks && bc) navigator.locks.request('osada-live', run).catch(() => {});
    else run();
    if (bc) bc.postMessage({ ask: 1 });
  }
  window.addEventListener('pagehide', () => { stopped = true; if (ctl) ctl.abort(); });
  window.addEventListener('pageshow', e => { if (e.persisted) start(); });
  start();

  window.osadaLive = {
    on(f) {
      subs.add(f);
      if (conn) f({ conn });
      return () => subs.delete(f);
    },
    get conn() { return conn; },
    get leading() { return leading; },
  };
})();
