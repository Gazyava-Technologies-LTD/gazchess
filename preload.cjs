const { contextBridge, ipcRenderer } = require('electron')
contextBridge.exposeInMainWorld('gaz', {
  action: name => ipcRenderer.send('action', name),
  pick: () => ipcRenderer.invoke('pick'),
  selected: area => ipcRenderer.send('selection', area),
  check: fen => ipcRenderer.invoke('validate', fen),
  analyze: job => ipcRenderer.send('analyze', job),
  onAnalysis: fn => ipcRenderer.on('info', (_, data) => fn(data))
})
