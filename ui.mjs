import { Chess } from './node_modules/chess.js/dist/esm/chess.js'
import { makeBoard, names, pieceSvg } from './board.mjs'
import { Scanner } from './screen.mjs'
import { synchronize, placement } from './tracking.mjs'
import { generatePosition, recoverSession } from './session.mjs'
import { sessionPosition } from './session-position.mjs'

const $ = id => document.getElementById(id)
const icons = {
  min: 'M5 12h14', exit:'M6 6l12 12M6 18L18 6',
  size:'M3 9h6V3M21 15h-6v6M3 3l6 6m6 6 6 6',
  expand:'M9 3H3v6M21 15v6h-6M3 3l6 6m6 6 6 6',
  undo:'M9 5l-6 6 6 6M3 11h11a6 6 0 0 1 6 6v2',
  reset:'M4 10a8.3 8.3 0 1 1 1 7M4 4v6h6',
  flip:'M3 8h17l-4-4M21 16H4l4 4',
  scan:'M9 4H4v5m11-5h5v5M4 15v5h5m6 0h5v-5M2 12h20',
  pick:'M4 9v6M9 4h6M9 20h6M20 9v6M2 2h5v5H2zM17 2h5v5h-5zM2 17h5v5H2zM17 17h5v5h-5z',
  stop:'M6 6h12v12H6z',
  trainer:'M7 6h10q4 0 4 4v6q0 3-3 3H6q-3 0-3-3v-6q0-4 4-4ZM12 6V3M8 11v2m8-2v2M10 16h4M1 12v2m22-2v2'
}
function icon(name) { return '<svg viewBox="0 0 24 24"><path d="'+icons[name]+'"/></svg>' }
document.querySelectorAll('[data-icon]').forEach(el => el.insertAdjacentHTML('afterbegin',icon(el.dataset.icon)))
document.querySelectorAll('button[title]').forEach(el => el.setAttribute('aria-label', el.title))
document.querySelectorAll('[data-action]').forEach(el => el.onclick = () => gaz.action(el.dataset.action))
$('logo').innerHTML = pieceSvg({color:'b',type:'n'})
const game = new Chess()
const board = makeBoard($('board'), game, () => { status('Позиция на своей доске.'); analyze() })
let job = 0, scanner, lost = false, previous, capturing = false
let autoTurn = false, generated = false

function status(text, type = '') {
  $('status').textContent = text
  for (const name of ['live','problem']) document.body.classList.toggle(name, type === name)
}

function odds(values) {
  const parts = values?.map(v => Math.round(v/10))
  if (parts) parts[values.indexOf(Math.max(...values))] += 100 - parts.reduce((a,b) => a+b)
  document.querySelectorAll('.bar i').forEach((el,i) => el.style.width = (values ? values[i]/10 : 0)+'%')
  document.querySelectorAll('.labels b').forEach((el,i) => el.textContent = parts ? parts[i]+'%' : '—')
}
function clear(text) {
  job++
  $('piece').textContent = ''
  $('move').className = 'long'
  $('move').textContent = text
  $('score').textContent = '—'
  $('score').className = ''
  $('depth').textContent = 'Stockfish 19'
  board.hint(null)
  odds(null)
}
function analyze() {
  $('side').value = game.turn()
  $('side').disabled = game.isCheck() || !capturing
  $('undo').disabled = !!scanner || !game.history().length
  $('turn').textContent = game.turn() === 'w' ? 'Ход белых' : 'Ход чёрных'
  $('dot').classList.toggle('black', game.turn() === 'b')
  clear('Ищу ход…')
  if (game.isGameOver()) {
    const white = game.turn() === 'b'
    if (game.isCheckmate()) {
      clear(white ? 'Мат · белые' : 'Мат · чёрные')
      odds(white ? [1000,0,0] : [0,0,1000])
    } else {
      clear(game.isStalemate() ? 'Пат' : 'Ничья')
      odds([0,1000,0])
    }
    $('turn').textContent = 'Партия окончена'
    return
  }
  gaz.analyze({ id: job, fen: game.fen(), ms: +$('time').value })
}
gaz.onAnalysis(data => {
  if (data.id !== job) return
  if (data.error) return clear(data.error)
  const {move, value, kind, wdl, depth} = data
  if (!/^[a-h][1-8][a-h][1-8][qrbn]?$/.test(move)) return
  const from = move.slice(0,2), to = move.slice(2,4)
  const piece = game.get(from)
  if (!piece) return
  $('move').className = ''
  $('move').innerHTML = from+'<span>→</span>'+to+(move[4] ? '='+move[4].toUpperCase() : '')
  $('piece').textContent = piece.type === 'k' && Math.abs(from.charCodeAt(0)-to.charCodeAt(0)) === 2 ? 'Рокировка' : names[piece.type]
  $('score').textContent = kind === 'mate' ? (value<0 ? '−' : '')+'M'+Math.abs(value) :
    (value > 0 ? '+' : '')+(value/100).toFixed(2).replace('.',',')
  $('score').classList.toggle('minus', value < 0)
  $('depth').textContent = 'Глубина '+depth+(data.done ? '' : '…')
  board.hint(move)
  odds(wdl)
})

function updateControls() {
  const active = !!scanner
  document.body.classList.toggle('scanning', active)
  $('auto').innerHTML = active ? icon('stop')+'Остановить' : icon('scan')+'Generate Session'
  $('manualTools').hidden = capturing
  $('sessionTools').hidden = !capturing
  for (const id of ['fen','reset','time','undo','flip']) $(id).disabled = active
  $('pick').disabled = active && !capturing
  $('undo').disabled = active || !game.history().length
  board.enable(!active)
}
function stop(message, error = false) {
  scanner?.stop()
  scanner = null
  generated = autoTurn = lost = capturing = false
  $('mask').hidden = true
  updateControls()
  status(message, error ? 'problem' : '')
  analyze()
}
function onFrame(next) {
  if (!capturing || next === previous) return
  previous = next
  const before = placement(game)
  if (!synchronize(game, next) && !(generated && recoverSession(game, next, autoTurn))) {
    if (!lost) {
      lost = true
      clear('Нет позиции')
      status('Открой всю доску или повтори поиск ↻', 'problem')
    }
    return
  }
  if (next !== before || lost) {
    if (next !== before) autoTurn = false
    lost = false
    board.reset()
    analyze()
  }
  status('Слежу за доской на экране', 'live')
}
async function scan(manual) {
  scanner?.stop()
  capturing = lost = false
  const session = scanner = new Scanner(onFrame, message => {
    if (scanner === session) stop(message,true)
  })
  clear('Ищу доску…')
  updateControls()
  $('mask').hidden = false
  status('Распознаю позицию из видеопотока…')
  try {
    const model = await session.start(manual, placement(game))
    if (scanner !== session) return
    const position = generatePosition(model, game)
    if (!position.keep) game.load(position.fen)
    autoTurn = !!position.guessed
    generated = !position.keep
    board.flip(model.flipped)
    board.reset()
    $('mask').hidden = true
    previous = placement(game)
    capturing = true
    $('bottom').value = model.flipped ? 'b' : 'w'
    updateControls()
    status(model.uncertain ? 'Слежу за доской · Проверь фигуры' :
      position.noHighlight ? 'Слежу за доской · Уточни очередь хода' : 'Слежу за доской на экране', 'live')
    analyze()
  } catch (e) {
    if (scanner !== session) return
    console.error(e)
    stop(e.message.length > 78 ? 'Ошибка распознавания. Повтори поиск.' : e.message,true)
  }
}
$('auto').onclick = () => scanner ? stop('Захват выключен. Можно ходить на мини-доске.') : scan(false)
$('refresh').onclick = () => scan(false)
$('pick').onclick = () => scan(true)
$('side').onchange = () => {
  try {
    const turn = $('side').value
    const castling = game.fen().split(' ')[2]
    game.load(sessionPosition(placement(game), {turn, castling}).fen)
    autoTurn = false
    if (lost) { previous = undefined; onFrame(scanner.flipped && scanner.raw ? [...scanner.raw].reverse().join('') : scanner.raw) }
    else { board.reset(); analyze(); status('Слежу за доской на экране', 'live') }
  } catch(e) { $('side').value = game.turn(); status(e.message,'problem') }
}
$('bottom').onchange = () => {
  const flipped = $('bottom').value === 'b'
  try {
    if (!scanner.raw) throw Error('Открой доску целиком.')
    const position = generatePosition({raw:scanner.raw, flipped})
    game.load(position.fen)
    previous = placement(game)
    scanner.flipped = flipped
    lost = false
    generated = true
    autoTurn = !!position.guessed
    board.flip(flipped)
    board.reset()
    analyze()
    status('Слежу за доской · Проверь очередь хода', 'live')
  } catch(e) { $('bottom').value = scanner.flipped ? 'b':'w'; status(e.message,'problem') }
}
$('time').onchange = analyze
$('flip').onclick = () => board.flip()
$('reset').onclick = () => { game.reset(); board.reset(); analyze(); status('Начальная позиция.') }
$('undo').onclick = () => { game.undo(); board.reset(); analyze() }
$('compact').onclick = () => {
  const small = document.body.classList.toggle('small')
  $('compact').innerHTML = icon(small ? 'expand' : 'size')
  $('compact').title = small ? 'Показать доску' : 'Компактный вид'
  gaz.action(small ? 'small' : 'big')
}

const dialog = document.querySelector('dialog')
$('fen').onclick = () => {
  $('position').value = game.fen()
  $('error').textContent = ''
  dialog.showModal()
  $('position').select()
}
$('cancel').onclick = () => dialog.close()
dialog.querySelector('form').onsubmit = async e => {
  e.preventDefault()
  const fen = await gaz.check($('position').value.trim())
  if (!fen) { $('error').textContent = 'Некорректная позиция FEN'; return }
  game.load(fen)
  dialog.close()
  board.reset()
  status('Позиция из FEN.')
  analyze()
}
analyze()
