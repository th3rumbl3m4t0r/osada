/* osada desktop (Round 40): osada in GNOME Files (and anything using GIO): a WebDAV mount of
   davs://<user>@<host>/dav/ with a password of its own (made here, kept sealed), and a bookmark in
   the side bar. GIO's mount ends with the session; osada desktop mounts it again when it starts
   (with --background from the session's autostart, when that is on). */
'use strict';
const fs = require('fs');
const os = require('os');
const path = require('path');
const cp = require('child_process');
const { config } = require('./config');

const BOOKMARKS = () => path.join(process.env.XDG_CONFIG_HOME || path.join(os.homedir(), '.config'), 'gtk-3.0', 'bookmarks');

function uri() {
  const u = new URL(config.server);
  const scheme = u.protocol === 'https:' ? 'davs' : 'dav';
  return `${scheme}://${encodeURIComponent(config.user)}@${u.host}/dav/`;
}

function bookmark(on) {
  const f = BOOKMARKS();
  let lines = [];
  try { lines = fs.readFileSync(f, 'utf8').split('\n').filter(Boolean); } catch (e) { /* none yet */ }
  const mine = uri();
  lines = lines.filter(l => l.split(' ')[0] !== mine);
  if (on) lines.push(`${mine} osada`);
  fs.mkdirSync(path.dirname(f), { recursive: true });
  fs.writeFileSync(f, lines.join('\n') + '\n');
}

/* gio mount with the password on its standard input: '' or what went wrong */
function mount(pw) {
  return new Promise(ok => {
    let child;
    try { child = cp.spawn('gio', ['mount', uri()], { stdio: ['pipe', 'pipe', 'pipe'] }); } catch (e) { ok('gio is not on this computer'); return; }
    let out = '';
    child.stdout.on('data', d => { out += d; });
    child.stderr.on('data', d => { out += d; });
    child.on('error', e => ok(e.code === 'ENOENT' ? 'gio is not on this computer (glib2)' : e.message));
    child.on('close', code => ok(code === 0 || /already mounted/i.test(out) ? '' : out.trim().split('\n').pop() || `gio mount: ${code}`));
    child.stdin.end(pw + '\n');
    setTimeout(() => { try { child.kill(); } catch (e) { /* gone */ } }, 30000);
  });
}

function unmount() {
  return new Promise(ok => {
    const child = cp.spawn('gio', ['mount', '-u', uri()], { stdio: 'ignore' });
    child.on('error', () => ok());
    child.on('close', () => ok());
  });
}

module.exports = { uri, bookmark, mount, unmount };
