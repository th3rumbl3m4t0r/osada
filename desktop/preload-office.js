/* osada desktop: what the office page may ask of the app (its own file only, by its token) */
'use strict';
const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('osadaDesktop', {
  read: t => ipcRenderer.invoke('local:read', t),
  stat: t => ipcRenderer.invoke('local:stat', t),
  write: (t, bytes, ifMatch) => ipcRenderer.invoke('local:write', t, bytes, ifMatch),
  writeNext: (t, name, bytes, overwrite) => ipcRenderer.invoke('local:writeNext', t, name, bytes, overwrite),
  user: () => ipcRenderer.invoke('local:user'),
});
