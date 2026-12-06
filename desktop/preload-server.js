/* osada desktop (Round 40): what osada's own pages may ask of the app (the main process checks
   that they are the server's): open a file on this computer as its settings say, the settings,
   LibreOffice's files from this computer (office.js) */
'use strict';
const { contextBridge, ipcRenderer } = require('electron');

// Round 41: osada's pages hold no LibreOffice in a frame here (no bridge in frames: the engine would
// come over the network; a frame is a cut-off window): files open in the office's own window
try { window.sessionStorage.setItem('osada.frame', 'no'); } catch (e) { /* no storage */ }

contextBridge.exposeInMainWorld('OsadaDesktop', {
  version: ipcRenderer.sendSync('desk:version'),
  open: req => ipcRenderer.invoke('desk:open', req),
  // Round 41: what a click on the file does here: 'osada' | 'program' | 'system' | null (osada's page)
  how: req => ipcRenderer.invoke('desk:how', req),
  settings: () => ipcRenderer.invoke('desk:settings'),
  // Round 46: the list's right-click menu: every way to open a file here, and the page's items
  menu: req => ipcRenderer.invoke('desk:menu', req),
  engine: (siteUrl, sums) => ipcRenderer.invoke('desk:engine', siteUrl, sums),
});
