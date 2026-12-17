const { spawn } = require('node:child_process')
const { createInterface } = require('node:readline')
const { Chess } = require('chess.js')

function position(fen) {
  if (typeof fen !== 'string' || fen.length > 150 || /[\r\n]/.test(fen)) throw Error('FEN')
  const board = new Chess(fen)
  const rights = board.fen().split(' ')[2]
  board.setCastlingRights('w', {})
  board.setCastlingRights('b', {})
  if (board.fen().split(' ')[2] !== rights) throw Error('Castling')
  const other = board.turn() === 'w' ? 'b' : 'w'
  const pieces = board.board().flat().filter(Boolean)
  if (board.isAttacked(pieces.find(p => p.type === 'k' && p.color === other).square, board.turn())) throw Error('Check')
  for (const color of ['w', 'b']) {
    const team = pieces.filter(p => p.color === color)
    if (team.length > 16 || team.filter(p => p.type === 'p').length > 8) throw Error('Count')
  }
  return board.fen()
}

function parseInfo(line, turn) {
  const match = line.match(/^info depth (\d+) .*?score (cp|mate) (-?\d+) wdl (\d+) (\d+) (\d+) .*? pv (.+)$/)
  if (!match) return null
  const [, depth, kind, value, win, draw, loss, pv] = match
  const wdl = [win, draw, loss].map(Number)
  return {
    depth: +depth, kind, value: +value * (turn === 'w' ? 1 : -1),
    wdl: turn === 'w' ? wdl : wdl.reverse(), moves: pv.trim().split(' ').slice(0, 5)
  }
}

// UCI has no request ID. Wait for the previous bestmove before starting a new search.
class Engine {
  constructor(report) {
    this.report = report
  }

  search({ id, fen, ms }) {
    const clean = position(fen)
    this.pending = { id, fen: clean, turn: clean.split(' ')[1], ms: [300, 900, 2500].includes(ms) ? ms : 900 }
    if (!this.child) this.start()
    if (this.active && !this.active.stopped) {
      this.active.stopped = true
      this.send('stop')
    }
    this.pump()
  }

  start() {
    this.ready = false
    const child = this.child = spawn(process.execPath, [require('stockfish').findEngine('single')], {
      env: { ...process.env, ELECTRON_RUN_AS_NODE: '1' }, windowsHide: true
    })
    const failure = () => {
      if (child !== this.child) return
      const request = this.pending || this.active
      this.close()
      if (request) this.report({ id: request.id, error: 'Движок остановился' })
    }
    child.once('error', failure)
    child.once('exit', failure)
    child.stdin.on('error', failure)
    child.stderr.on('data', data => console.error(String(data)))
    createInterface({ input: child.stdout }).on('line', line => {
      if (child !== this.child) return
      if (line === 'uciok') this.send('setoption name UCI_ShowWDL value true\nsetoption name Hash value 64\nisready')
      if (line === 'readyok') {
        this.ready = true
        this.pump()
      }
      const job = this.active
      if (!job) return
      if (line.startsWith('bestmove ')) {
        const move = line.split(' ')[1]
        if (!job.stopped) this.report({ ...job.info, id: job.id, move, done: true })
        this.active = null
        this.pump()
      } else if (!job.stopped) {
        const info = parseInfo(line, job.turn)
        if (!info) return
        job.info = info
        if (info.depth >= 7) this.report({ ...info, id: job.id, move: info.moves[0] })
      }
    })
    this.send('uci')
  }

  send(line) { this.child.stdin.write(line + '\n') }

  pump() {
    if (!this.ready || this.active || !this.pending) return
    this.active = this.pending
    this.pending = null
    this.send('position fen ' + this.active.fen + '\ngo movetime ' + this.active.ms)
  }

  close() {
    this.child?.kill()
    this.child = this.active = this.pending = null
    this.ready = false
  }
}

module.exports = { Engine, parseInfo, position }
