import { Chess } from './node_modules/chess.js/dist/esm/chess.js'
import { makeBoard } from './board.mjs'

const game = new Chess()
const side = document.getElementById('side')
const turn = document.getElementById('turn')
const board = makeBoard(document.getElementById('board'),game,update)
let timer

// Light sparring opponent. Prefer material and avoid immediate recaptures.
function computer() {
  const values = { p:1, n:3, b:3, r:5, q:9, k:1000 }
  const score = move => (values[move.captured] || 0) + (move.promotion ? values[move.promotion]-1 : 0)
  let best = -Infinity, choice
  for (const move of game.moves({verbose:true})) {
    game.move(move)
    const replies = game.moves({verbose:true})
    const danger = Math.max(0, ...replies.map(score))
    const result = score(move) - danger + (game.isCheckmate() ? 999 : 0) +
      (game.isCheck() ? .35 : 0) + (/[c-f][4-5]/.test(move.to) ? .45 : 0) + Math.random()
    game.undo()
    if (result > best) { best = result; choice = move }
  }
  game.move(choice)
  board.reset()
  update()
}
function update() {
  const bot = side.value !== 'both' && game.turn() !== side.value
  board.enable(!bot && !game.isGameOver())
  if (game.isGameOver()) {
    turn.textContent = game.isCheckmate() ? (game.turn() === 'w' ? 'Победили чёрные' : 'Победили белые') : 'Ничья'
  } else {
    turn.textContent = bot ? 'Ход компьютера' : game.turn() === 'w' ? 'Ход белых' : 'Ход чёрных'
    if (bot) timer = setTimeout(computer, 850)
  }
}
function restart() {
  clearTimeout(timer)
  game.reset()
  board.reset()
  board.flip(side.value === 'b')
  if (side.value === 'b') {
    turn.textContent = 'Начать партию'
    board.enable(false)
    document.getElementById('restart').textContent = 'Старт'
    return
  }
  document.getElementById('restart').textContent = 'Сначала'
  update()
}
side.onchange = restart
document.getElementById('restart').onclick = e => {
  if (e.currentTarget.textContent === 'Старт') {
    e.currentTarget.textContent = 'Сначала'
    update()
  } else restart()
}
update()
