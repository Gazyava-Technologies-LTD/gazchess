import { START } from './vision.mjs'

export function placement(chess) {
  return chess.fen().split(' ')[0].replaceAll('/', '').replace(/[1-8]/g, s => '.'.repeat(+s))
}

function offset(square) {
  return (8 - +square[1]) * 8 + square.charCodeAt(0) - 97
}

// A capture or castle must also match completely. Never reconstruct castling
// or en-passant rights by guessing from the currently visible pieces.
export function synchronize(game, next) {
  if (!next) return false
  const current = placement(game)
  if (current === next) return true
  if (next === START) { game.reset(); return true }
  if (game.history().length) {
    const last = game.undo()
    if (placement(game) === next) return true
    game.move(last)
  }
  const sources = game.moves({ verbose:true }).filter(m => {
    const i = offset(m.from)
    return current[i] !== next[i]
  })
  for (const move of sources) {
    game.move(move)
    if (placement(game) === next) return true
    game.undo()
  }
  // With a fast reply the first new frame can already contain two plies.
  for (const move of sources) {
    game.move(move)
    const middle = placement(game)
    for (const reply of game.moves({ verbose:true })) {
      const i = offset(reply.from)
      if (middle[i] === next[i]) continue
      game.move(reply)
      if (placement(game) === next) return true
      game.undo()
    }
    game.undo()
  }
  return false
}
