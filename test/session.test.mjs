import test from 'node:test'
import assert from 'node:assert/strict'
import { Chess } from 'chess.js'
import { generatePosition, lastMoveHint, recoverSession } from '../session.mjs'
import { placement } from '../tracking.mjs'
import { reverse } from '../recognition.mjs'
import { START } from '../vision.mjs'

const mid = new Chess()
for (const move of ['e4','e5','Nf3','Nc6','Bb5']) mid.move(move)
const raw = placement(mid)

test('A midgame screenshot can begin a fresh session on either side', () => {
  const pos = generatePosition({raw, flipped:false, marked:[61,25]},new Chess())
  assert.equal(pos.turn,'b')
  assert.equal(pos.castling,'-')
  assert.equal(placement(new Chess(pos.fen)),raw)
  const black = generatePosition({raw:reverse(raw), flipped:true, marked:[2,38]})
  assert.deepEqual(black,pos)
  assert.equal(generatePosition({raw,flipped:false},mid).fen,mid.fen())
  assert.equal(generatePosition({raw:START,flipped:false}).fen,new Chess().fen())
})
test('Unknown side can recover from the first move without a new scan', () => {
  const pos = generatePosition({raw,flipped:false})
  assert.ok(pos.noHighlight)
  const session = new Chess(pos.fen)
  const source = new Chess(mid.fen())
  source.move('a6')
  assert.equal(recoverSession(session,placement(source),false),false)
  assert.equal(recoverSession(session,placement(source),true),true)
  assert.equal(session.turn(),'w')
  assert.equal(placement(source),placement(session))
})
test('Use a visible double push for en passant; ignore a selection', () => {
  const board = new Chess()
  for (const move of ['e4','c5','e5','d5']) board.move(move)
  const raw = placement(board)
  assert.deepEqual(lastMoveHint(raw,[27]),{})
  assert.deepEqual(lastMoveHint(raw,[3,4]),{})
  assert.equal(generatePosition({raw,marked:[11,27]}).ep,'d6')
})
test('Observe a castle after starting without history', () => {
  const source = new Chess(mid.fen())
  source.move('a6')
  const session = new Chess(generatePosition({raw:placement(source)}).fen)
  assert.equal(session.fen().split(' ')[2],'-')
  source.move('O-O')
  assert.equal(recoverSession(session,placement(source),false),true)
  assert.equal(placement(source),placement(session))
})
