import { SQUARES } from './node_modules/chess.js/dist/esm/chess.js'

export const names = {p:'Пешка', n:'Конь', b:'Слон', r:'Ладья', q:'Ферзь', k:'Король'}
const figures = {
  p: '<path d="M17 37c0-7 6-7 6-17a9 9 0 1 1 14 0c0 10 6 10 6 17l-3 3H20Z"/>',
  n: '<path d="M20 41c3-10 12-10 12-19l-13 9q-5 3-8-4l-1-3 12-13V5l8 5C44 9 48 26 44 41Z"/><path class="line" d="M33 15c7 3 8 11 8 18M22 18l2-1M15 25h1"/>',
  b: '<circle cx="30" cy="9" r="4"/><path d="M21 39C5 26 26 15 30 11c4 4 25 15 9 28Z"/><path class="line" d="M38 18l-9 10M20 33h20"/>',
  r: '<path d="M17 40l3-17-6-4V8h8v6h5V8h6v6h5V8h8v11l-6 4 3 17Z"/><path class="line" d="M20 23h20M19 36h22"/>',
  q: '<path d="m18 40-8-24 13 10 7-16 7 16 13-10-8 24Z"/><circle cx="10" cy="15" r="3.7"/><circle cx="30" cy="9" r="3.7"/><circle cx="50" cy="15" r="3.7"/><path class="line" d="M18 35q12-4 24 0"/>',
  k: '<path d="M30 5v13M24 10h12" stroke-width="4"/><path d="M18 40C1 15 21 13 30 21c9-8 29-6 12 19Z"/><path class="line" d="M30 21v10M18 35q12-5 24 0"/>'
}

export function pieceSvg({type,color}) {
  return '<svg viewBox="0 0 60 60" class="figure '+color+'">'+figures[type]+
    '<path d="M18 40h24l1 5q5 1 5 7H12q0-6 5-7Z"/><path class="line" d="M18 45h24"/></svg>'
}

export function makeBoard(container, game, changed) {
  let selected, flipped = false, hint = null, enabled = true
  const squares = new Map()
  const layer = document.createElement('div')
  layer.className = 'layer'
  function render() {
    container.replaceChildren()
    const targets = selected ? game.moves({ square: selected, verbose: true }).map(m => m.to) : []
    const last = game.history({ verbose:true }).at(-1)
    for (let i=0; i<64; i++) {
      const sq = SQUARES[flipped ? 63-i : i]
      const piece = game.get(sq)
      const cell = document.createElement('div')
      cell.className = 'cell ' + ((i + Math.floor(i/8))%2 ? 'dark' : 'light')
      cell.dataset.square = sq
      if (piece) cell.innerHTML = pieceSvg(piece)
      if (i%8 === 0) cell.dataset.rank = sq[1]
      if (i>=56) cell.dataset.file = sq[0]
      if (sq === selected) cell.classList.add('selected')
      if (targets.includes(sq)) cell.classList.add(piece ? 'take' : 'target')
      if (sq === last?.from || sq === last?.to) cell.classList.add('last')
      if (piece?.type === 'k' && piece.color === game.turn() && game.isCheck()) cell.classList.add('check')
      squares.set(sq, cell)
      container.append(cell)
    }
    container.append(layer)
    drawHint()
  }
  function drawHint() {
    layer.replaceChildren()
    if (!hint || selected) return
    const coords = sq => {
      const i = SQUARES.indexOf(sq), pos = flipped ? 63-i : i
      return [(pos%8)*100+50, Math.floor(pos/8)*100+50]
    }
    const [x,y] = coords(hint.slice(0,2)), [tx,ty] = coords(hint.slice(2,4))
    const dx = tx-x, dy = ty-y
    const length = Math.hypot(dx,dy)
    const angle = Math.atan2(dy,dx)*180/Math.PI
    layer.innerHTML = '<svg viewBox="0 0 800 800"><g transform="translate('+x+' '+y+') rotate('+angle+')">'+
      '<path d="M 12 -10 H '+(length-38)+' v -15 l 42 25 -42 25 v -15 H 12 a 10 10 0 0 1 0 -20Z" fill="#c0ff58" stroke="#264625" stroke-width="3.5" stroke-linejoin="round"/></g></svg>'
  }
  function choose(sq) {
    if (!enabled || game.isGameOver()) return
    if (selected) {
      const move = game.moves({square:selected, verbose:true}).find(m => m.to===sq && (!m.promotion || m.promotion === 'q'))
      if (move) {
        game.move(move)
        selected = hint = null
        render()
        changed()
        return
      }
    }
    selected = selected !== sq && game.get(sq)?.color === game.turn() ? sq : null
    render()
  }
  let down
  container.onpointerdown = e => {
    if (e.button !== 0 || !enabled) return
    down = e.target.closest('.cell')?.dataset.square
    if (down && game.get(down)?.color === game.turn() && down !== selected) choose(down)
    else down = null
  }
  container.onpointerup = e => {
    const sq = e.target.closest('.cell')?.dataset.square
    if (sq && down !== sq) choose(sq)
    down = null
  }
  render()
  return {
    reset() { selected = hint = null; render() },
    hint(move) { hint = move; drawHint() },
    flip(to = !flipped) { flipped = to; render() },
    enable(value) { enabled = value; selected = null; container.classList.toggle('locked', !value); render() }
  }
}
