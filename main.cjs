const { app, BrowserWindow, ipcMain, desktopCapturer, session, screen } = require('electron')
const path = require('node:path')
const { Engine, position } = require('./engine.cjs')
const { classify, closeClassifier } = require('./inference.cjs')
const smoke = process.argv.includes('--smoke')
let widget, picker, trainer
const engine = new Engine(info => {
  if (widget && !widget.isDestroyed()) widget.webContents.send('info', info)
})
const prefs = {
  preload: path.join(__dirname, 'preload.cjs'),
  contextIsolation: true, sandbox: true, nodeIntegration: false, backgroundThrottling: false
}

function protect(win) {
  win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }))
  win.webContents.on('will-navigate', e => e.preventDefault())
  if (smoke) win.webContents.on('console-message', event => console.log(event.message))
  return win
}

function selectArea() {
  const target = screen.getDisplayMatching(widget.getBounds())
  return new Promise(resolve => {
    let area = null
    picker = protect(new BrowserWindow({
      ...target.bounds, frame: false, transparent: true, alwaysOnTop: true,
      skipTaskbar: true, resizable: false, hasShadow: false, show: false, webPreferences: prefs
    }))
    picker.setAlwaysOnTop(true, 'screen-saver')
    picker.once('ready-to-show', () => picker?.show())
    const submit = (event, box) => {
      if (event.sender !== picker.webContents) return
      area = box
      picker.close()
    }
    ipcMain.on('selection', submit)
    picker.once('closed', () => {
      ipcMain.removeListener('selection', submit)
      picker = null
      widget?.show()
      resolve(area)
    })
    widget.hide()
    picker.loadFile('pick.html')
  })
}

async function openTrainer() {
  if (trainer) { trainer.show(); return trainer }
  const { workArea: work } = screen.getDisplayMatching(widget.getBounds())
  const width = Math.min(700, work.height - 110, work.width - 380)
  trainer = protect(new BrowserWindow({
    title: 'GazChess • Тренировка', autoHideMenuBar: true,
    width, height: width + 76, minWidth: 350, minHeight: 430,
    x: work.x + Math.max(0, Math.round((work.width - 350 - width) / 2)),
    y: work.y + Math.round((work.height - width - 76) / 2),
    backgroundColor: '#171b20', webPreferences: prefs
  }))
  trainer.once('closed', () => { trainer = null })
  await trainer.loadFile('trainer.html')
  return trainer
}

async function start() {
  const { workArea: work } = screen.getPrimaryDisplay()
  const width = 342
  widget = protect(new BrowserWindow({
    title: 'GazChess', width, height: Math.min(668, work.height),
    x: work.x + work.width - width - 22, y: work.y + Math.max(0, Math.round((work.height - 668) / 2)),
    frame: false, resizable: false, maximizable: false, fullscreenable: false, alwaysOnTop: true,
    backgroundColor: '#16191e', webPreferences: prefs
  }))
  session.defaultSession.setDisplayMediaRequestHandler(async (request, callback) => {
    try {
      if (request.frame !== widget.webContents.mainFrame || request.audioRequested) return callback({})
      const display = screen.getDisplayMatching(widget.getBounds())
      const items = await desktopCapturer.getSources({ types: ['screen'], thumbnailSize: { width: 0, height: 0 } })
      const source = items.find(s => s.display_id === String(display.id)) || (items.length === 1 && items[0])
      callback(source ? { video: source } : {})
    } catch { callback({}) }
  })

  ipcMain.handle('validate', (_, fen) => {
    try { return position(fen) } catch { return null }
  })
  ipcMain.handle('classify', (event, tiles) => {
    if (event.sender !== widget.webContents) throw Error('Invalid sender')
    return classify(tiles)
  })
  ipcMain.handle('pick', e => {
    if (e.sender === widget.webContents && !picker) return selectArea()
  })
  ipcMain.on('analyze', (event, job) => {
    if (event.sender !== widget.webContents) return
    try { engine.search(job) } catch { event.reply('info', { id: job.id, error: 'Проверь позицию' }) }
  })
  ipcMain.on('action', (event, action) => {
    if (event.sender !== widget.webContents) return
    if (action === 'exit') widget.close()
    if (action === 'min') widget.minimize()
    if (action === 'trainer') openTrainer()
    if (action === 'small' || action === 'big') {
      const area = screen.getDisplayMatching(widget.getBounds()).workArea
      const { x, y } = widget.getBounds()
      const height = Math.min(area.height, action === 'small' ? 254 : 668)
      widget.setBounds({ x, y: Math.min(y, area.y + area.height - height), width, height })
    }
  })
  widget.once('closed', () => { widget = null; app.quit() })
  await widget.loadFile('index.html')
  if (smoke) await require('./test/smoke.cjs')(widget, openTrainer)
}

if (!smoke && !app.requestSingleInstanceLock()) app.quit()
else {
  app.on('second-instance', () => { widget?.show(); widget?.focus() })
  app.on('before-quit', () => { engine.close(); closeClassifier() })
  app.whenReady().then(start).catch(error => {
    console.error(error)
    closeClassifier()
    engine.close()
    app.exit(1)
  })
}
