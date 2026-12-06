/* osada desktop (Round 40): its settings, in <userData>/config.json (0600). Passwords are sealed with
   the system's keyring where there is one (Electron's safeStorage), else only encoded: the file's
   mode is then all that guards them. */
'use strict';
const { app, safeStorage } = require('electron');
const fs = require('fs');
const path = require('path');

const config = {
  // the osada (its origin) and who this computer is paired as there
  server: '',
  user: '',
  // the desktop / WebDAV password osada made for this computer (sealed)
  pw: '',
  // the one GNOME Files uses (sealed); files: osada is in Files
  filesPw: '',
  files: false,
  // where files open: by extension, and by file ("<server>\n<loc>\n<path>"); {how: osada|program|system, app, appName}
  open: { types: {}, files: {} },
  // files on this computer opened in the office lately
  recent: [],
  // the bundled engine's checksums, kept (by size and time)
  engine: {},
  autostart: false,
};

const file = () => path.join(app.getPath('userData'), 'config.json');

function load() {
  try { Object.assign(config, JSON.parse(fs.readFileSync(file(), 'utf8'))); } catch (e) { /* first start */ }
  config.open = Object.assign({ types: {}, files: {} }, config.open || {});
  config.open.types = config.open.types || {};
  config.open.files = config.open.files || {};
  return config;
}

function save() {
  fs.mkdirSync(path.dirname(file()), { recursive: true, mode: 0o700 });
  const tmp = file() + '.' + process.pid;
  fs.writeFileSync(tmp, JSON.stringify(config, null, 1), { mode: 0o600 });
  fs.renameSync(tmp, file());
}

function seal(s) {
  if (!s) return '';
  try { if (safeStorage.isEncryptionAvailable()) return 'enc:' + safeStorage.encryptString(s).toString('base64'); } catch (e) { /* no keyring */ }
  return 'plain:' + Buffer.from(s).toString('base64');
}

function unseal(v) {
  if (!v) return '';
  try {
    if (v.startsWith('enc:')) return safeStorage.decryptString(Buffer.from(v.slice(4), 'base64'));
    if (v.startsWith('plain:')) return Buffer.from(v.slice(6), 'base64').toString();
  } catch (e) { /* another keyring: pair again */ }
  return '';
}

function remember(p) {
  config.recent = [p].concat((config.recent || []).filter(x => x !== p)).slice(0, 12);
  save();
}

module.exports = { config, load, save, seal, unseal, remember };
