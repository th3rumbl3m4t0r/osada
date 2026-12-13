/* osada desktop (Round 57): synced folders, through osada-sync (a program of its own: the folders
   stay in sync when this app is closed). The app runs its commands as this user: status --json,
   setup (a WebDAV password of its own, "osada-sync on <computer>", on its standard input), add,
   remove, once; and on Linux the systemd user service. On FreeBSD the service is rc.d (root's):
   the settings show the two lines to run. */
'use strict';
const os = require('os');
const cp = require('child_process');
const apps = require('./apps');

const bin = () => apps.which('osada-sync');

/* a command's { code, out, err }. Its end is also seen from its output's end: the child's exit may
   never reach Node here (GLib's own SIGCHLD handling, e.g. while a notification looks for a D-Bus,
   takes it), so 1.5 s after both pipes closed it is taken as ended with code null. */
function proc(cmd, args, { input = null, timeout = 30000 } = {}) {
  return new Promise(ok => {
    let out = '', err = '', done = false, closed = 0, child;
    const end = code => { if (done) return; done = true; clearTimeout(t); ok({ code, out, err }); };
    const t = setTimeout(() => { err += `\n${cmd}: timed out`; try { child.kill(); } catch (e) { /* gone */ } end(-1); }, timeout);
    try { child = cp.spawn(cmd, args, { stdio: ['pipe', 'pipe', 'pipe'] }); } catch (e) { err = e.message; end(127); return; }
    const pipeEnd = () => { if (++closed === 2) setTimeout(() => end(null), 1500); };
    child.stdout.on('data', d => { out += d; }).on('close', pipeEnd);
    child.stderr.on('data', d => { err += d; }).on('close', pipeEnd);
    child.on('error', e => { err += e.message; end(127); });
    child.on('close', code => end(typeof code === 'number' ? code : -1));
    child.stdin.on('error', () => { /* it did not read it */ });
    child.stdin.end(input == null ? '' : input);
  });
}

/* osada-sync's output, or an Error with its last line (a failure's last line is "osada-sync: …") */
async function run(args, { input = null, timeout = 120000, exe = bin() } = {}) {
  if (!exe) throw new Error('osada-sync is not installed');
  const r = await proc(exe, args, { input, timeout });
  const last = (r.err || r.out).trim().split('\n').pop() || '';
  if (r.code === 0 || (r.code === null && !/^osada-sync: /.test(last))) return r.out;
  throw new Error((last || `${args[0]}: ${r.code}`).replace(/^osada-sync: /, ''));
}

async function sh(cmd, args, timeout = 30000) {
  const exe = apps.which(cmd);
  if (!exe) return { code: 127, out: '', err: `${cmd}: not found` };
  const r = await proc(exe, args, { timeout });
  return Object.assign(r, { code: r.code === null ? (r.err.trim() ? 1 : 0) : r.code });
}

const systemd = () => process.platform === 'linux' && !!apps.which('systemctl');

/* how the service is: { kind: 'systemd' | 'rc' | 'none', on, running, why } */
async function service() {
  if (systemd()) {
    const a = await sh('systemctl', ['--user', 'is-active', 'osada-sync']);
    const e = await sh('systemctl', ['--user', 'is-enabled', 'osada-sync']);
    if (/Failed to connect|No medium|not been booted|DBUS_SESSION_BUS_ADDRESS/i.test(a.err + e.err)) {
      return { kind: 'none', on: false, running: await running(), why: 'no systemd user session here' };
    }
    return { kind: 'systemd', on: e.out.trim() === 'enabled', running: a.out.trim() === 'active' };
  }
  return { kind: process.platform === 'freebsd' ? 'rc' : 'none', on: false, running: await running() };
}

async function running() {
  const r = await sh('pgrep', ['-u', String(os.userInfo().uid), '-x', 'osada-sync']);
  return r.code === 0 && r.out.trim() !== '';
}

async function status() {
  const exe = bin();
  const out = { installed: !!exe, platform: process.platform, localUser: os.userInfo().username, host: os.hostname() };
  if (!exe) return out;
  try { Object.assign(out, JSON.parse(await run(['status', '--json'], { exe }))); } catch (e) { out.error = e.message; }
  out.service = await service();
  return out;
}

/* the running one reads its settings again (a folder added or removed) */
async function reload() {
  const s = await service();
  if (s.kind === 'systemd' && s.running) await sh('systemctl', ['--user', 'reload', 'osada-sync']);
  else if (s.running) await sh('pkill', ['-HUP', '-u', String(os.userInfo().uid), '-x', 'osada-sync']);
}

async function setService(on) {
  if (!systemd()) throw new Error('no systemd here: see the lines below');
  const r = await sh('systemctl', ['--user', on ? 'enable' : 'disable', '--now', 'osada-sync'], 60000);
  if (r.code !== 0) throw new Error((r.err || r.out).trim().split('\n').pop() || 'systemctl failed');
  if (on && process.platform === 'linux' && apps.which('loginctl')) {
    // without it the service ends with the last session: harmless to ask, it may be refused
    await sh('loginctl', ['enable-linger', os.userInfo().username]);
  }
}

const setup = (server, user, pw) => run(['setup', server, user], { input: pw + '\n', timeout: 60000 });
const add = (local, remote) => run(['add', local, remote], { timeout: 30 * 60000 }).then(async o => { await reload(); return o; });
const remove = local => run(['remove', local]).then(async o => { await reload(); return o; });
const once = () => run(['once'], { timeout: 30 * 60000 });

module.exports = { bin, status, setup, add, remove, once, setService };
