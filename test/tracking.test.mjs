import test from 'node:test'
import assert from 'node:assert/strict'
import { Chess } from 'chess.js'
import { placement, synchronize } from '../tracking.mjs'

function frameAfter(fen, ...moves) {
  const expected = new Chess(fen)
  for (const move of moves) expected.move(move)
  const actual = new Chess(fen)
  assert.equal(synchronize(actual, placement(expected)), true)
  assert.equal(actual.fen(), expected.fen())
  assert.deepEqual(actual.history(), expected.history())
  return actual
}

test('A midgame session can skip the frame between two castles without guessing rights', () => {
  const fen = 'r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 27 35'
  const castled = frameAfter(fen, 'O-O', 'O-O-O')
  const noRights = new Chess(fen.replace('KQkq', '-'))
  assert.equal(synchronize(noRights, placement(castled)), false)
  assert.equal(noRights.fen(), fen.replace('KQkq', '-'))
})

test('Two plies preserve en passant, promotion captures and same-square recaptures', () => {
  // The check from b3 rules out d6 followed by a normal capture on d6.
  frameAfter('8/3p4/4k3/4P3/8/1B6/8/K7 b - - 0 42', 'd5', 'exd6+')
  frameAfter('1r5k/P7/6p1/8/8/8/8/7K w - - 13 54', 'axb8=N', 'Kh7')
  frameAfter('7k/8/2p5/3p4/4P3/8/8/K7 w - - 0 21', 'exd5', 'cxd5')
})

test('Noisy video frames leave move history and en passant rights intact', () => {
  const fen = '7k/3p4/8/4P3/8/8/8/K7 b - - 0 42'
  const game = frameAfter(fen, 'd5')
  const saved = game.fen()
  const valid = placement(game)
  for (const bad of [null, valid.slice(1), valid + '.', valid.replace('P', '?'),
    valid.replace('P', '.'), valid.replace('P', 'Q'), '.'.repeat(64)]) {
    assert.equal(synchronize(game, bad), false)
    assert.equal(game.fen(), saved)
    assert.deepEqual(game.history(), ['d5'])
  }
  assert.equal(synchronize(game, placement(new Chess(fen))), true)
  assert.equal(game.fen(), fen)
})

test('Returning to the initial layout by legal moves preserves repetition history', () => {
  const game = new Chess(), source = new Chess()
  for (let cycle = 0; cycle < 2; cycle++) {
    for (const move of ['Nf3', 'Nf6', 'Ng1', 'Ng8']) {
      source.move(move)
      assert.equal(synchronize(game, placement(source)), true)
      assert.equal(game.fen(), source.fen())
    }
  }
  assert.equal(game.isThreefoldRepetition(), true)
})
