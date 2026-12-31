const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('setup', {
  snapshot: () => ipcRenderer.invoke('snapshot'),
  on: (channel, listener) => ipcRenderer.on(channel, (_event, payload) => listener(payload)),
  command: (name) => ipcRenderer.send('command', name),
  bars: (levels) => ipcRenderer.send('bars', levels),
  closePlayer: () => ipcRenderer.send('close-player'),
});
