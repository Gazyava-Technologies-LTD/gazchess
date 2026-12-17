import { Chess, DEFAULT_POSITION, SQUARES } from './node_modules/chess.js/dist/esm/chess.js'

// Home squares only tell us which rights are possible. A king or rook may
// already have moved and returned, so this is not the default set of rights.
export function plausibleCastling(placement) {
  if (typeof placement !== 'string' || !/^[prnbqkPRNBQK.]{64}$/.test(placement)) {
    throw Error('Не удалось распознать все 64 клетки.')
  }
  const at = square => placement[SQUARES.indexOf(square)]
  let rights = ''
  if (at('e1') === 'K') {
    if (at('h1') === 'R') rights += 'K'
    if (at('a1') === 'R') rights += 'Q'
  }
  if (at('e8') === 'k') {
    if (at('h8') === 'r') rights += 'k'
    if (at('a8') === 'r') rights += 'q'
  }
  return rights || '-'
}

function checkMaterial(board) {
  const pieces = board.board().flat().filter(Boolean)
  for (const color of ['w', 'b']) {
    // Every extra queen, rook, knight or bishop of the same square color
    // requires a promoted pawn.
    const stock = { q: 1, r: 2, n: 2, light: 1, dark: 1, k: 1 }
    let pawns = 0
    for (const piece of pieces) {
      if (piece.color !== color) continue
      const key = piece.type === 'b' ? board.squareColor(piece.square) : piece.type
      if (key === 'p' || --stock[key] < 0) pawns++
    }
    if (pawns > 8) throw Error('Невозможный набор фигур. Проверь распознавание.')
  }
}

// Replaying the double push validates the pawn, both empty squares and the
// actual possibility of a legal capture, including pins.
function checkEnPassant(ranks, ep, king) {
  const [file, rank] = ep
  const [mover, from, to] = rank === '6' ? ['b', file+'7', file+'5'] : ['w', file+'2', file+'4']
  const board = new Chess(ranks + ' ' + mover + ' - - 0 1')
  const pawn = board.get(to)
  const error = Error('Невозможное взятие на проходе.')
  if (pawn?.type !== 'p' || pawn.color !== mover || board.get(from) || board.get(ep)) throw error
  board.remove(to)
  board.put(pawn, from)
  if (board.isAttacked(king, mover)) throw error
  try { board.move({ from, to }) } catch { throw error }
  if (board.fen().split(' ')[3] !== ep) throw error
}

// Placement order is a8..h1. An unknown turn is reported separately so the
// UI can offer a choice even though FEN always requires a side to move.
export function sessionPosition(placement, { turn, castling, ep = '-' } = {}) {
  const possible = plausibleCastling(placement)
  const ranks = placement.match(/.{8}/g).map(row => row.replace(/\.+/g, dots => dots.length)).join('/')
  const initial = ranks === DEFAULT_POSITION.split(' ')[0]
  castling ??= initial ? 'KQkq' : '-'
  if (castling !== '-' && (typeof castling !== 'string' || !castling || !/^K?Q?k?q?$/.test(castling) ||
      [...castling].some(right => !possible.includes(right)))) {
    throw Error('Проверь права на рокировку.')
  }
  if (typeof ep !== 'string' || !/^(-|[a-h][36])$/.test(ep)) throw Error('Неверное поле взятия на проходе.')
  let board
  try { board = new Chess(ranks + ' w - - 0 1') } catch {
    throw Error('Проверь королей и пешки на крайних рядах.')
  }
  checkMaterial(board)
  const whiteKing = SQUARES[placement.indexOf('K')]
  const blackKing = SQUARES[placement.indexOf('k')]
  const whiteCheck = board.attackers(whiteKing, 'b').length
  const blackCheck = board.attackers(blackKing, 'w').length
  if ((whiteCheck && blackCheck) || whiteCheck > 2 || blackCheck > 2) throw Error('Невозможное положение королей.')
  let inferredTurn = whiteCheck || initial ? 'w' : blackCheck ? 'b' : null
  if (ep !== '-') {
    const next = ep[1] === '6' ? 'w' : 'b'
    if (inferredTurn && next !== inferredTurn) throw Error('Взятие на проходе противоречит шаху.')
    checkEnPassant(ranks, ep, next === 'w' ? whiteKing : blackKing)
    inferredTurn = next
  }
  turn ??= inferredTurn ?? 'w'
  if (!['w','b'].includes(turn) || (inferredTurn && turn !== inferredTurn)) throw Error('Проверь очередь хода.')
  const fen = [ranks, turn, castling, ep, 0, 1].join(' ')
  return { fen, turn, inferredTurn, castling, ep }
}
