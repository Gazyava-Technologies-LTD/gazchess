const { app, BrowserWindow } = require('electron')
const { mkdirSync, writeFileSync } = require('node:fs')
const { setTimeout: sleep } = require('node:timers/promises')
const assert = require('node:assert/strict')

// Interactive integration check on the local practice board only.
module.exports = async function run(widget, openTrainer) {
  const run = script => widget.webContents.executeJavaScript(script, true)
  const state = () => run("['status','turn','move','depth','score'].map(i=>document.getElementById(i).innerText)")
  const wait = async (test, timeout=6000) => {
    const until = Date.now()+timeout
    while (Date.now()<until) {
      const current = await state()
      if (test(current)) { console.log(current); return }
      await sleep(100)
    }
    throw Error(JSON.stringify(await state()))
  }
  mkdirSync('.smoke',{recursive:true})
  const snap = async name => writeFileSync('.smoke/'+name+'.png', (await widget.webContents.capturePage()).toPNG())
  try {
    await wait(s=>s[2].includes('→') && !s[3].includes('…'))
    assert.equal(await run("document.getElementById('auto').innerText"), 'Generate Session')
    assert.equal(await run("gaz.classify(new Float32Array(65536)).then(data => data.placement)"), '8/8/8/8/8/8/8/8')
    await snap('initial')
    const trainer = await openTrainer()
    trainer.setAlwaysOnTop(true, 'floating')
    trainer.show()
    trainer.focus()
    await sleep(450)
    const board = await trainer.webContents.executeJavaScript("document.getElementById('board').getBoundingClientRect().toJSON()")
    await run("document.getElementById('auto').click()")
    await wait(s=>s[0].includes('Слежу'))
    await sleep(550)
    async function perform(...squares) {
      for (const sq of squares) {
        const point = await trainer.webContents.executeJavaScript('document.querySelector("[data-square='+sq+']").getBoundingClientRect().toJSON()')
        for (const type of ['mouseDown','mouseUp']) trainer.webContents.sendInputEvent({type,button:'left',clickCount:1,x:Math.round(point.x+point.width/2),y:Math.round(point.y+point.height/2)})
        await sleep(60)
      }
    }
    await perform('e2','e4')
    await wait(s=>s[1].includes('чёрных') && s[2].includes('→'))
    await wait(s=>s[1].includes('белых') && s[2].includes('→'))
    await snap('live')
    await run("document.getElementById('compact').click()")
    await sleep(200)
    assert.equal(widget.getBounds().height,254)
    await snap('compact')
    await run("document.getElementById('auto').click()")
    await wait(s=>s[0].includes('выключен'))
    await run("document.getElementById('compact').click();document.getElementById('pick').click()")
    let picker
    for (let n=0; n<50 && !picker; n++) {
      await sleep(100)
      picker = BrowserWindow.getAllWindows().find(w=>w.isVisible() && w.webContents.getURL().endsWith('pick.html'))
    }
    assert.ok(picker)
    const origin = trainer.getContentBounds(), overlay = picker.getContentBounds()
    const x = Math.round(origin.x + board.left - overlay.x), y = Math.round(origin.y + board.top - overlay.y)
    picker.webContents.sendInputEvent({type:'mouseDown',button:'left',clickCount:1,x,y})
    await sleep(50)
    for (const type of ['mouseMove','mouseUp']) {
      picker.webContents.sendInputEvent({type,button:'left',clickCount:1,x:x+board.width,y:y+board.height})
      await sleep(60)
    }
    await wait(s=>s[0].includes('Слежу') && s[1].includes('белых') && s[2].includes('→'))
    await run("document.getElementById('auto').click()")
    // Disconnect before playing. There is no shared game or FEN between
    // these windows. Recognition has to start from a non-opening frame.
    await run("document.getElementById('reset').click()")
    await trainer.webContents.executeJavaScript("document.querySelector('select').value='both';document.querySelector('select').dispatchEvent(new Event('change'))")
    trainer.focus()
    await perform('e2','e4','e7','e5','g1','f3','b8','c6','f1','b5','a7','a6','b5','c6')
    await run("document.getElementById('auto').click()")
    await wait(s=>s[0].includes('Слежу') && s[1].includes('чёрных') && s[2].includes('→'))
    await snap('midgame')
    await perform('d7','c6')
    await wait(s=>s[0].includes('Слежу') && s[1].includes('белых') && s[2].includes('→'))
    await run("document.getElementById('auto').click();document.getElementById('fen').click()")
    assert.equal(await run("document.getElementById('position').value.split(' ')[0]"),'r1bqkbnr/1pp2ppp/p1p5/4p3/4P3/5N2/PPPP1PPP/RNBQK2R')
    console.log('SMOKE PASS')
  } catch (e) {
    await snap('error')
    throw e
  }
  app.quit()
}
