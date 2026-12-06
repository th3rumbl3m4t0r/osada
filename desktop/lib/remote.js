/* osada desktop (Round 40): talking to osada with this computer's desktop / WebDAV password:
   WebDAV (/dav/~<loc>/…: GET, PUT, LOCK, UNLOCK, COPY, PROPFIND) and its questions (/api/desktop/…).
   Chromium's network (net.fetch): the system's proxy and certificates. */
'use strict';
const os = require('os');
const { net } = require('electron');
const { config, unseal } = require('./config');

class HttpError extends Error {
  constructor(status, msg) { super(msg || `osada answered ${status}`); this.status = status; }
}

function auth() {
  const pw = unseal(config.pw);
  if (!config.server || !config.user || !pw) throw new HttpError(401, 'this computer is not paired with osada yet');
  return 'Basic ' + Buffer.from(`${config.user}:${pw}`).toString('base64');
}

function enc(p) { return String(p || '').split('/').filter(Boolean).map(encodeURIComponent).join('/'); }

/* a file's WebDAV address by its place's id (stable: a renamed mount keeps it) */
function href(loc, p) { return `/dav/~${encodeURIComponent(loc)}/${enc(p)}`; }

async function req(method, url, { headers = {}, body, timeout = 60000 } = {}) {
  const ctl = new AbortController();
  const t = setTimeout(() => ctl.abort(), timeout);
  try {
    return await net.fetch(config.server + url, { method, headers: { authorization: auth(), ...headers }, body, signal: ctl.signal, bypassCustomProtocolHandlers: true, credentials: 'omit' });
  } finally {
    clearTimeout(t);
  }
}

async function json(url) {
  const r = await req('GET', url);
  if (!r.ok) throw new HttpError(r.status, (await r.text().catch(() => '')).slice(0, 300) || undefined);
  return r.json();
}

const me = () => json('/api/desktop/me');
const who = (loc, p) => json(`/api/desktop/who/${encodeURIComponent(loc)}/${enc(p)}`);

function owner(appName) {
  return `${config.user}: ${appName || 'a program'} on ${os.hostname()} (osada desktop)`;
}

const LOCKINFO = o => `<?xml version="1.0" encoding="utf-8"?><D:lockinfo xmlns:D="DAV:"><D:lockscope><D:exclusive/></D:lockscope><D:locktype><D:write/></D:locktype><D:owner>${o.replace(/&/g, '&amp;').replace(/</g, '&lt;')}</D:owner></D:lockinfo>`;

/* a lock of the file for `secs`: its token, or {held: true} when someone has it */
async function lock(h, appName, secs = 600) {
  const r = await req('LOCK', h, { headers: { 'content-type': 'application/xml; charset=utf-8', depth: '0', timeout: `Second-${secs}` }, body: LOCKINFO(owner(appName)) });
  if (r.status === 423) return { held: true };
  if (!r.ok) throw new HttpError(r.status, (await r.text().catch(() => '')).slice(0, 300) || undefined);
  const token = (r.headers.get('lock-token') || '').replace(/^<|>$/g, '');
  if (!token) throw new HttpError(500, 'osada gave no lock token');
  return { token };
}

/* the lock again: true, false when osada no longer has it (restarted, it ended) */
async function refresh(h, token, secs = 600) {
  const r = await req('LOCK', h, { headers: { if: `(<${token}>)`, timeout: `Second-${secs}` } });
  if (r.ok) return true;
  if (r.status === 412 || r.status === 409 || r.status === 404) return false;
  throw new HttpError(r.status);
}

async function unlock(h, token) {
  const r = await req('UNLOCK', h, { headers: { 'lock-token': `<${token}>` } });
  return r.ok || r.status === 409;
}

async function get(h) {
  const r = await req('GET', h, { timeout: 600000 });
  if (!r.ok) throw new HttpError(r.status);
  return { bytes: Buffer.from(await r.arrayBuffer()), etag: r.headers.get('etag') || '' };
}

/* the file's bytes up: {status, etag} (412: changed there meanwhile; 423: someone else's lock) */
async function put(h, bytes, { token, etag, create } = {}) {
  const headers = { 'content-type': 'application/octet-stream' };
  if (token) headers.if = `(<${token}>)`;
  if (etag) headers['if-match'] = etag;
  if (create) headers['if-none-match'] = '*';
  const r = await req('PUT', h, { headers, body: bytes, timeout: 600000 });
  return { status: r.status, etag: r.headers.get('etag') || '', ok: r.ok };
}

/* a copy on osada: 201, or 412 when the name is taken */
async function copy(from, to) {
  const r = await req('COPY', from, { headers: { destination: config.server + to, overwrite: 'F', depth: '0' } });
  return r.status;
}

async function exists(h) {
  const r = await req('PROPFIND', h, { headers: { depth: '0' } });
  return r.status === 207;
}

module.exports = { HttpError, href, enc, req, me, who, lock, refresh, unlock, get, put, copy, exists, owner };
