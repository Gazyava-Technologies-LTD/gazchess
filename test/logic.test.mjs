import test from 'node:test'
import assert from 'node:assert/strict'
import { Chess } from 'chess.js'
import { Engine, parseInfo, position } from '../engine.cjs'
import { synchronize, placement } from '../tracking.mjs'
import { START, findBoard, calibrate, readBoard } from '../vision.mjs'

test('Legal single and double moves, takeback, unknown frames and reset', () => {
  const game = new Chess(), source = new Chess()
  assert.equal(placement(game),START)
  for (const sequence of [['e4','c5'],['Nf3'],['d6','Bb5+'],['Bd7'],['Bxd7+','Qxd7'],['O-O']]) {
    for (const move of sequence) source.move(move)
    assert.ok(synchronize(game, placement(source)))
    assert.equal(game.fen(),source.fen())
  }
  source.undo()
  assert.ok(synchronize(game, placement(source)))
  assert.equal(synchronize(game,'.'.repeat(64)),false)
  assert.equal(synchronize(game,null),false)
  assert.equal(game.fen(),source.fen())
  assert.deepEqual(game.history(),source.history())
  assert.ok(synchronize(game, START))
  assert.equal(game.fen(),new Chess().fen())
})
test('Keep en-passant rights and recognize underpromotion', () => {
  const source = new Chess(), game = new Chess()
  for (const san of ['e4','a5','e5','d5','exd6']) {
    source.move(san)
    assert.ok(synchronize(game,placement(source)))
    assert.equal(game.fen(),source.fen())
  }
  game.load('7k/P7/8/8/8/8/8/7K w - - 0 1')
  source.load(game.fen())
  source.move('a8=N')
  assert.ok(synchronize(game,placement(source)))
  assert.equal(game.fen(),source.fen())
})

test('Engine output has a fixed white perspective and legal FEN', () => {
  const line = 'info depth 17 seldepth 18 multipv 1 score cp 63 wdl 308 691 1 nodes 900 pv c7c5 g1f3'
  assert.deepEqual(parseInfo(line, 'b'), { depth:17, kind:'cp', value:-63, wdl:[1,691,308], moves:['c7c5','g1f3'] })
  assert.equal(parseInfo(line.replace('cp 63','mate -2'),'b').value,2)
  assert.throws(()=>position(new Chess().fen()+'\nquit'))
  assert.throws(()=>position('8/8/8/8/8/8/8/8 w - - 0 1'))
  assert.throws(()=>position('8/8/8/8/8/8/4k3/4K3 w - - 0 1'))
})

test('The newest search wins and returns a real Stockfish mate', {timeout:8000}, async () => {
  const target = new Chess()
  for (const move of ['f3','e5','g4']) target.move(move)
  let engine
  try {
    const result = await new Promise((resolve,reject) => {
      let submitted = false
      engine = new Engine(info => {
        if (info.error) reject(Error(info.error))
        if (info.id === 1 && !submitted) {
          submitted = true
          engine.search({id:2,fen:new Chess().fen(),ms:300})
          engine.search({id:3,fen:target.fen(),ms:300})
        }
        if (info.done) resolve(info)
      })
      engine.search({id:1,fen:new Chess().fen(),ms:900})
    })
    assert.equal(result.id,3)
    assert.equal(result.kind,'mate')
    assert.equal(result.value,-1)
    assert.equal(result.move,'d8h4')
    assert.deepEqual(result.wdl,[0,0,1000])
  } finally { engine?.close() }
})

// Synthetic piece silhouettes with per-tile colours, highlights and two orientations.
function picture(board, flipped = false, size = 40, margin = 0, highlight = []) {
  const width = size*8+margin*2
  const data = new Uint8ClampedArray(width*width*4)
  for (let i=0;i<64;i++) {
    const sq = flipped ? 63-i : i
    const piece = board[sq], type = 'pnbrqk'.indexOf(piece.toLowerCase())
    for (let y=0;y<size;y++) for (let x=0;x<size;x++) {
      const px = x/size, py = y/size
      const bg = highlight.includes(sq) ? [208,191,85] : (i+Math.floor(i/8))%2 ? [121,157,86] : [232,237,208]
      const ink = type !== -1 && Math.abs(px-.5)<.2 && py>.11+type*.05 && py<.81
      const color = ink ? (piece.toLowerCase()===piece ? [32,26,30] : [255,255,255]) : bg
      const offset = ((margin + Math.floor(i/8)*size+y)*width + margin+i%8*size+x)*4
      data.set(color,offset)
    }
  }
  return { data, width, height:width }
}
test('Auto-detection and rejection of a blank screen', () => {
  for (const pitch of [30,51,78,95]) {
    const frame = picture(START,false,pitch,29)
    assert.deepEqual(findBoard(frame),{x:29,y:29,size:8*pitch})
    frame.data.fill(0)
    assert.equal(findBoard(frame),undefined)
  }
})
test('Both orientations, changed background, opening and known positions', () => {
  for (const flipped of [true,false]) {
    const initial = picture(START, flipped)
    const model = calibrate(initial)
    assert.equal(model.flipped,flipped)
    assert.equal(readBoard(initial,model),START)
    const game = new Chess()
    game.move('e4')
    game.move('e5')
    const after = picture(placement(game),flipped,40,0,[12,28])
    assert.equal(readBoard(after,model),placement(game))
    assert.equal(calibrate(after).reference,placement(game))
    game.move('Nf3')
    const mid = picture(placement(game),flipped)
    assert.throws(()=>calibrate(mid))
    assert.equal(calibrate(mid,placement(game)).flipped,flipped)
    mid.data.fill(0)
    assert.equal(readBoard(mid,model),null)
  }
})
