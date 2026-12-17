import { Chess, SQUARES } from './node_modules/chess.js/dist/esm/chess.js'
import { START } from './vision.mjs'

function expand(fen) {
  return fen.split(' ')[0].replaceAll('/', '').replace(/[1-8]/g, s => '.'.repeat(+s))
}

export function placement(chess) {
  return expand(chess.fen())
}

// A legal move must vacate its origin. Even a castle changes only four
// squares. On the final ply, new pieces can only belong to the moving side.
function origins(from, to, turn, plies) {
  const pieces = turn === 'w' ? 'PNBRQK' : 'pnbrqk'
  const squares = []
  let changed = 0
  for (let i = 0; i < 64; i++) {
    if (from[i] === to[i]) continue
    if (++changed > 4 * plies) return []
    if (plies === 1 && to[i] !== '.' && !pieces.includes(to[i])) return []
    if (pieces.includes(from[i])) squares.push(SQUARES[i])
  }
  return changed < 2 ? [] : squares
}

// A capture or castle must also match completely. Never reconstruct castling
// or en-passant rights by guessing from the currently visible pieces.
export function synchronize(game, next) {
  if (typeof next !== 'string' || next.length !== 64 || /[^.pnbrqkPNBRQK]/.test(next)) return false
  const current = placement(game)
  if (current === next) return true

  const moves = origins(current, next, game.turn(), 2)
    .flatMap(square => game.moves({ square, verbose: true }))
  const direct = moves.find(move => expand(move.after) === next)
  if (direct) {
    game.move(direct)
    return true
  }

  // A fast reply can hide the first move. Check the complete pair without
  // committing speculative moves or reconstructing the session history.
  const other = game.turn() === 'w' ? 'b' : 'w'
  for (const move of moves) {
    const sources = origins(expand(move.after), next, other, 1)
    if (!sources.length) continue
    const after = new Chess(move.after)
    for (const square of sources) {
      const reply = after.moves({ square, verbose: true }).find(m => expand(m.after) === next)
      if (reply) {
        game.move(move)
        game.move(reply)
        return true
      }
    }
  }

  const last = game.undo()
  if (last) {
    if (expand(last.before) === next) return true
    game.move(last.san)
  }
  // Returning the knights home can legally restore the initial layout.
  // Only reset after ruling out a continuation or a one-ply takeback.
  if (next === START) { game.reset(); return true }
  return false
}
