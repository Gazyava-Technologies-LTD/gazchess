import { Chess, SQUARES } from './node_modules/chess.js/dist/esm/chess.js'
import { placement, synchronize } from './tracking.mjs'
import { sessionPosition, plausibleCastling } from './session-position.mjs'
import { reverse } from './recognition.mjs'
import { START } from './vision.mjs'

// Two highlighted squares often expose the last move. A selection, check
// highlight or annotation alone is not enough to assign a turn.
export function lastMoveHint(pieces, marked) {
  if (marked.length !== 2) return {}
  const from = marked.find(i => pieces[i] === '.')
  const to = marked.find(i => pieces[i] !== '.')
  if (from == null || to == null) return {}
  const mover = pieces[to], turn = /[A-Z]/.test(mover) ? 'b' : 'w'
  const double = (mover === 'P' && SQUARES[from][1] === '2' && to === from-16) ||
                 (mover === 'p' && SQUARES[from][1] === '7' && to === from+16)
  return { turn, ep:double ? SQUARES[(from+to)/2] : '-' }
}

export function generatePosition({raw, flipped, marked = []}, current) {
  const pieces = flipped ? reverse(raw) : raw
  if (current && placement(current) === pieces) return { fen:current.fen(), keep:true }
  // Recover the exact history and rights if the board is still in the opening.
  const opening = new Chess()
  if (pieces === START || synchronize(opening,pieces)) return { fen:opening.fen() }
  const base = sessionPosition(pieces)
  if (base.inferredTurn) return base
  const hint = lastMoveHint(pieces, flipped ? marked.map(i=>63-i) : marked)
  if (hint.ep && hint.ep !== '-') {
    try { return sessionPosition(pieces, hint) } catch { /* No legal en-passant capture. */ }
  }
  return { ...sessionPosition(pieces, {turn:hint.turn}), guessed:true, noHighlight:!hint.turn }
}

// Correct ambiguous first turn from the next observed legal transition.
// Only reinstate a castling right if an actual castle is visible on screen.
export function recoverSession(game, next, allowTurnChange) {
  if (!next) return false
  const before = placement(game)
  const turns = [game.turn()]
  if (allowTurnChange) turns.push(game.turn()==='w'?'b':'w')
  const possible = plausibleCastling(before)
  for (const turn of turns) {
    const home = turn === 'w' ? 60 : 4
    const king = turn === 'w' ? 'K' : 'k'
    const castle = before[home] === king && next[home] === '.' && (next[home+2] === king || next[home-2] === king)
    if (!castle && turn === game.turn()) continue
    const right = next[home+2] === king ? king : (turn === 'w'?'Q':'q')
    const castling = castle && possible.includes(right) ? right : '-'
    let candidate
    try { candidate = new Chess(sessionPosition(before,{turn,castling}).fen) } catch { continue }
    if (!synchronize(candidate,next)) continue
    game.load(candidate.fen())
    return true
  }
  return false
}
