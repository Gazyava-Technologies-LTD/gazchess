// RGB samples stay in memory. All coordinates in this module are video pixels.
function diff(data, a, b) {
  return Math.max(Math.abs(data[a] - data[b]), Math.abs(data[a+1] - data[b+1]), Math.abs(data[a+2] - data[b+2]))
}

export { findBoard } from './detect.mjs'

const n = 24
function tile(image, index) {
  const { width, data } = image
  const side = width / 8, x = index % 8, y = Math.floor(index / 8)
  const at = (u, v) => 4 * (Math.floor((y+v)*side) * width + Math.floor((x+u)*side))
  // Background per square also accounts for last-move highlights.
  const corners = [.10,.16,.22,.78,.84,.9].flatMap(u => [.08,.17,.92].map(v => at(u,v)))
  let bg = corners[0], count = 0
  for (const i of corners) {
    const same = corners.filter(j => diff(data, i, j) < 12).length
    if (same > count) { count = same; bg = i }
  }
  const pixels = new Float32Array(n*n)
  let total = 0, light = 0
  for (let r = 0; r < n; r++) {
    for (let c = 0; c < n; c++) {
      const i = at(.11 + .78*(c+.5)/n, .06 + .88*(r+.5)/n)
      const strength = Math.min(1, Math.max(0, (diff(data, bg, i) - 12) / 36))
      const luma = (data[i]+data[i+1]+data[i+2])/765
      // Background is zero. White and black contours have opposite signs.
      pixels[r*n+c] = strength * (2*luma - 1)
      total += strength
      light += luma * strength
    }
  }
  return { pixels, ink: total/(n*n), light: light/Math.max(1,total), bg: data.slice(bg, bg+3) }
}

function tiles(image) {
  return Array.from({ length: 64 }, (_, i) => tile(image,i))
}

function palette(cells) {
  return [0,1].map(parity => {
    const same = cells.filter((_, i) => (i + Math.floor(i/8)) % 2 === parity)
    return [0,1,2].map(channel => same.map(t => t.bg[channel]).sort((a,b)=>a-b)[16])
  })
}

export function boardColors(image) {
  const cells = tiles(image)
  const colors = palette(cells)
  const different = (a,b) => Math.max(...a.map((v,i)=>Math.abs(v-b[i])))
  const marked = []
  for (const [i,cell] of cells.entries()) {
    if (different(colors[(i+Math.floor(i/8))%2], cell.bg) >= 16) marked.push(i)
  }
  const local = different(colors[0],[232,233,218]) < 5 && different(colors[1],[118,150,139]) < 5
  return { local, marked }
}

function distance(a, b) {
  let sum = 0
  for (let i = 0; i < a.pixels.length; i++) {
    const delta = a.pixels[i] - b.pixels[i]
    sum += delta * delta
  }
  return sum / a.pixels.length
}

export const START = 'rnbqkbnrpppppppp' + '.'.repeat(32) + 'PPPPPPPPRNBQKBNR'

function buildModel(cells, reference, flipped) {
  const templates = []
  const backgrounds = palette(cells)
  const lights = { w:[], b:[] }
  for (let i = 0; i < 64; i++) {
    const piece = reference[flipped ? 63-i : i]
    const cell = cells[i]
    if ((piece === '.') !== (cell.ink < .10)) return
    if (piece !== '.') {
      templates.push({ piece, cell })
      lights[piece === piece.toUpperCase() ? 'w':'b'].push(cell.light)
    }
  }
  const mean = values => values.reduce((a,b) => a+b,0)/values.length
  if (mean(lights.w) - mean(lights.b) < .08) return
  return { flipped, backgrounds, templates }
}

// A known position supplies all metadata invisible on screen (including turn).
// Also recognize an opening with one pawn move per side before capture started.
export function calibrate(image, known = START) {
  const cells = tiles(image)
  for (const reference of new Set([known,START])) {
    for (const flipped of [false,true]) {
      const model = buildModel(cells, reference, flipped)
      if (model) return { ...model, reference }
    }
  }
  for (const flipped of [false,true]) {
    const opening = START.split('')
    const occupied = i => cells[flipped ? 63-i : i].ink >= .10
    for (const [rank, step] of [[48,-8],[8,8]]) {
      for (let i = rank; i < rank+8; i++) {
        if (occupied(i)) continue
        const to = occupied(i+step) ? i+step : i+2*step
        opening[to] = START[i]
        opening[i] = '.'
      }
    }
    const reference = opening.join('')
    const model = buildModel(cells, reference, flipped)
    if (model) return { ...model, reference }
  }
  throw Error('Открой стартовую позицию или укажи FEN.')
}

export function readBoard(image, model) {
  const cells = tiles(image)
  let matches = 0
  const pieces = cells.map(cell => {
    if (model.backgrounds.some(bg => bg.every((v,i) => Math.abs(cell.bg[i] - v) < 24))) matches++
    if (cell.ink < .10) return '.'
    let best = .19, piece = '?'
    for (const template of model.templates) {
      const score = distance(template.cell, cell)
      if (score < best) { best = score; piece = template.piece }
    }
    return piece
  })
  if (matches < 52 || pieces.includes('?')) return null
  return (model.flipped ? pieces.reverse() : pieces).join('')
}
