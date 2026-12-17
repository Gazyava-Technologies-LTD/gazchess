// RGB samples stay in memory. All coordinates in this module are video pixels.
function diff(data, a, b) {
  return Math.max(Math.abs(data[a] - data[b]), Math.abs(data[a+1] - data[b+1]), Math.abs(data[a+2] - data[b+2]))
}

// Find the seven internal file boundaries in an empty middle rank.
// Use rank boundaries in the same file to reject text, toolbars and other grids.
export function findBoard({ data, width: w, height: h }) {
  const offset = (x, y) => 4 * (Math.floor(y) * w + Math.floor(x))
  const candidates = new Map()
  for (let y = 12; y < h - 12; y += 6) {
    const edges = []
    let last = 0
    for (let x = 1; x < w; x++) {
      const i = offset(x, y)
      if (diff(data, i, i - 4) < 14) continue
      if (x - last > 3) edges.push(x)
      last = x
    }
    for (let e = 0; e + 6 < edges.length; e++) {
      const cell = (edges[e+6] - edges[e]) / 6
      if (cell < 23 || cell * 8 > h + 2) continue
      const left = edges[e] - cell
      if (left < -2 || left + cell*8 > w + 2) continue
      let aligned = true
      for (let k = 1; k < 6; k++) {
        if (Math.abs(edges[e+k] - edges[e] - k*cell) > 2) aligned = false
      }
      if (!aligned) continue
      const x = left + 3.5 * cell
      for (let t = y+1; t <= y + cell+2 && t < h; t++) {
        if (diff(data, offset(x, t), offset(x, t-1)) < 14) continue
        for (const rank of [3, 4, 5]) {
          const top = t - rank * cell
          if (top < -2 || top + cell*8 > h + 2) continue
          const a = offset(left + 2.5*cell, top + 2.5*cell)
          const b = offset(left + 3.5*cell, top + 2.5*cell)
          if (diff(data, a, b) < 18) continue
          let score = 0
          for (let r = 0; r < 8; r++) {
            for (let f = 0; f < 8; f++) {
              const ref = (r + f) % 2 ? b : a
              const point = offset(left + (f + 0.18)*cell, top + (r + 0.12)*cell)
              if (diff(data, ref, point) < 15) score++
            }
          }
          if (score < 52) continue
          const size = Math.round(8*cell)
          const box = { x: Math.max(0, Math.round(left)), y: Math.max(0, Math.round(top)), size }
          candidates.set([box.x,box.y,size].join(','), { box, score: score * size })
        }
        break
      }
    }
  }
  return [...candidates.values()].sort((a,b) => b.score - a.score)[0]?.box
}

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
  const backgrounds = []
  const lights = { w:[], b:[] }
  for (let i = 0; i < 64; i++) {
    const piece = reference[flipped ? 63-i : i]
    const cell = cells[i]
    if ((piece === '.') !== (cell.ink < .10)) return
    if (piece !== '.') {
      templates.push({ piece, cell })
      lights[piece === piece.toUpperCase() ? 'w':'b'].push(cell.light)
    }
    const parity = (i + Math.floor(i/8)) % 2
    if (!backgrounds[parity]) {
      const tiles = cells.filter((_, j) => (j + Math.floor(j/8)) % 2 === parity)
      backgrounds[parity] = [0,1,2].map(channel => tiles.map(t => t.bg[channel]).sort((a,b)=>a-b)[16])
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
