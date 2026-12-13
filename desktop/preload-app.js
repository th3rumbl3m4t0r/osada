/* osada desktop (Round 40): what the app's own windows ask of it: the files open in programs,
   the settings, the choice of how to open a file */
'use strict';
const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('osadaApp', {
  open: {
    list: () => ipcRenderer.invoke('of:list'),
    done: id => ipcRenderer.invoke('of:done', id),
    again: id => ipcRenderer.invoke('of:again', id),
    show: id => ipcRenderer.invoke('of:show', id),
    osada: () => ipcRenderer.invoke('of:osada'),
    settings: () => ipcRenderer.invoke('of:settings'),
    onChange: f => ipcRenderer.on('of:changed', (_e, list) => f(list)),
  },
  settings: {
    get: () => ipcRenderer.invoke('set:get'),
    apps: ext => ipcRenderer.invoke('set:apps', ext),
    type: (ext, choice) => ipcRenderer.invoke('set:type', ext, choice),
    forget: key => ipcRenderer.invoke('set:forget', key),
    files: on => ipcRenderer.invoke('set:files', on),
    autostart: on => ipcRenderer.invoke('set:autostart', on),
    server: url => ipcRenderer.invoke('set:server', url),
    unpair: () => ipcRenderer.invoke('set:unpair'),
    sync: () => ipcRenderer.invoke('set:sync'),
    syncSetup: () => ipcRenderer.invoke('set:syncSetup'),
    syncPick: () => ipcRenderer.invoke('set:syncPick'),
    syncAdd: (local, remote) => ipcRenderer.invoke('set:syncAdd', local, remote),
    syncRemove: local => ipcRenderer.invoke('set:syncRemove', local),
    syncOnce: () => ipcRenderer.invoke('set:syncOnce'),
    syncService: on => ipcRenderer.invoke('set:syncService', on),
  },
  ask: {
    init: n => ipcRenderer.invoke('ow:init', n),
    choose: (n, choice) => ipcRenderer.invoke('ow:choose', n, choice),
  },
});
