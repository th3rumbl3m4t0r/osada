/* osada desktop: what the start page may ask of the app */
'use strict';
const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('osadaStart', {
  config: () => ipcRenderer.invoke('start:config'),
  server: url => ipcRenderer.invoke('start:server', url),
  pick: () => ipcRenderer.invoke('start:pick'),
  open: p => ipcRenderer.invoke('start:open', p),
});
