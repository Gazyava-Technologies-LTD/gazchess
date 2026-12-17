import test from 'node:test'
import assert from 'node:assert/strict'
import { Chess, DEFAULT_POSITION } from 'chess.js'
import { plausibleCastling, sessionPosition } from '../session-position.mjs'
import { position } from '../engine.cjs'

const cells = ranks => ranks.split(' ')[0].replaceAll('/', '').replace(/[1-8]/g, n => '.'.repeat(+n))

test('Start and midgame have different defaults for turn and castling', () => {
  const start = cells(DEFAULT_POSITION)
  assert.deepEqual(sessionPosition(start), {
    fen: DEFAULT_POSITION, turn: 'w', inferredTurn: 'w', castling: 'KQkq', ep: '-'
  })
  const mid = cells('r3k3/8/8/8/8/8/8/4K2R')
  assert.equal(plausibleCastling(mid), 'Kq')
  assert.deepEqual(sessionPosition(mid), {
    fen: 'r3k3/8/8/8/8/8/8/4K2R w - - 0 1', turn: 'w', inferredTurn: null, castling: '-', ep: '-'
  })
  const chosen = sessionPosition(mid, { turn:'b', castling:'q' })
  assert.equal(chosen.fen, 'r3k3/8/8/8/8/8/8/4K2R b q - 0 1')
  assert.ok(new Chess(chosen.fen).moves().includes('O-O-O'))
  assert.equal(chosen.inferredTurn, null)
  assert.equal(position(chosen.fen), chosen.fen)
  for (const castling of ['k', 'Q', 'qq', '', '-k', 'K\nquit']) {
    assert.throws(() => sessionPosition(mid, { castling }))
  }
  assert.throws(() => sessionPosition(mid, { turn:'?' }))
  assert.equal(plausibleCastling(cells('r4k1r/8/8/8/8/8/8/R2K3R')), '-')
})

test('Check determines which side must move, including checkmate', () => {
  const check = cells('7k/8/8/8/8/8/8/K6R')
  assert.equal(sessionPosition(check).inferredTurn, 'b')
  assert.throws(() => sessionPosition(check, { turn: 'w' }))
  const mate = sessionPosition(cells('8/8/8/8/8/2k5/1q6/K7'))
  assert.equal(mate.inferredTurn, 'w')
  assert.ok(new Chess(mate.fen).isCheckmate())
})

test('Reject malformed or impossible recognitions and allow promoted material', () => {
  for (const placement of [
    null, '.'.repeat(63), '.'.repeat(65), '.'.repeat(63)+'?', '.'.repeat(64),
    cells('7k/8/8/8/8/8/8/KK6'), cells('8/8/8/8/8/8/1k6/K7'),
    cells('P6k/8/8/8/8/8/8/K7'), cells('r6k/8/8/8/8/8/8/K6R'),
    cells('7k/8/8/8/8/1P6/PPPPPPPP/K7'), cells('7k/8/8/8/8/8/PPPPPPPP/KQQ5'),
    cells('7k/8/8/8/8/8/PPPPPPPP/KB1B4')
  ]) assert.throws(() => sessionPosition(placement))
  const promoted = sessionPosition(cells('7k/8/8/8/8/8/PPPPPPP1/KQQ5'))
  assert.equal(position(promoted.fen), promoted.fen)
})

test('Validate supplied en-passant rights for both colors; never infer them from pawns alone', () => {
  const white = cells('7k/8/8/3pP3/8/8/8/K7')
  const black = cells('7k/8/8/8/3Pp3/8/8/K7')
  assert.equal(sessionPosition(white).ep, '-')
  for (const [placement,ep,turn] of [[white,'d6','w'],[black,'d3','b']]) {
    const result = sessionPosition(placement, { ep })
    assert.equal(result.inferredTurn, turn)
    assert.equal(position(result.fen), result.fen)
    assert.ok(new Chess(result.fen).moves().includes('exd'+ep[1]))
  }
  assert.throws(() => sessionPosition(white, { ep:'d6', turn:'b' }))
  for (const ep of ['d4', 'f6', 'd3', 'd6\nquit']) assert.throws(() => sessionPosition(white, { ep }))
  for (const ranks of [
    '7k/8/8/3p4/8/8/8/K7', '7k/3n4/8/3pP3/8/8/8/K7',
    '7k/8/3n4/3pP3/8/8/8/K7', '4r2k/8/8/3pP3/8/8/8/4K3'
  ]) assert.throws(() => sessionPosition(cells(ranks), { ep:'d6' }))
})
