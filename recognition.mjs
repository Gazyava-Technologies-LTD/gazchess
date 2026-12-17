import { extractTiles, rgbaToGray } from './node_modules/@scoriiu/fenshot/dist/tiles.js'
import { resolveOrientation } from './node_modules/@scoriiu/fenshot/dist/fen.js'
import { boardColors, calibrate, readBoard, START } from './vision.mjs'
import { pieceSvg } from './board.mjs'

const expand = placement => placement.replaceAll('/','').replace(/[1-8]/g, s=>'.'.repeat(+s))
const compact = pieces => pieces.match(/.{8}/g).map(row=>row.replace(/\.+/g, dots=>dots.length)).join('/')
export const reverse = pieces => [...pieces].reverse().join('')

// The local trainer uses its own drawings. Build templates from the same
// paths, so the first frame can already be an endgame in this theme too.
let trainingModel
function trainingTemplates() {
  if (trainingModel) return trainingModel
  const canvas = document.createElement('canvas')
  canvas.width = canvas.height = 640
  const ctx = canvas.getContext('2d')
  for (let i=0; i<64; i++) {
    const row = Math.floor(i/8), col = i%8
    ctx.save()
    ctx.translate(col*80, row*80)
    ctx.fillStyle = (row+col)%2 ? '#76968b' : '#e8e9da'
    ctx.fillRect(0,0,80,80)
    const type = START[i].toLowerCase(), black = row < 2
    if (type !== '.') {
      const holder = document.createElement('div')
      holder.innerHTML = pieceSvg({type, color:black ? 'b':'w'})
      ctx.translate(1.6,1.6)
      ctx.scale(1.28,1.28)
      ctx.lineJoin = ctx.lineCap = 'round'
      for (const shape of holder.querySelectorAll('path,circle')) {
        const path = new Path2D(shape.getAttribute('d') || '')
        if (shape.tagName === 'circle') path.arc(+shape.getAttribute('cx'),+shape.getAttribute('cy'),+shape.getAttribute('r'),0,2*Math.PI)
        const line = shape.classList.contains('line')
        ctx.lineWidth = +shape.getAttribute('stroke-width') || (black && line ? 2.3 : 2.9)
        ctx.strokeStyle = black ? (line ? '#bbc6c6' : '#11181c') : '#192129'
        ctx.fillStyle = black ? '#202932' : '#fffef5'
        if (!line) ctx.fill(path)
        ctx.stroke(path)
      }
    }
    ctx.restore()
  }
  trainingModel = calibrate(ctx.getImageData(0,0,640,640))
  return trainingModel
}

function orient(raw, known) {
  if (known === raw) return false
  if (known === reverse(raw)) return true
  return resolveOrientation(compact(raw)).orientation === 'black'
}

export function asTiles(image) {
  const { data, width, height } = image
  return extractTiles(rgbaToGray(data,width,height), {x0:0,y0:0,x1:width,y1:height})
}

// The CNN always returns screen order. Fix orientation once at the beginning
// of the stream, even when a pawn advances or the last pawn is captured.
export async function recognize(image, known, classify, local = trainingTemplates) {
  const { local: trainer, marked } = boardColors(image)
  if (trainer) {
    const model = local()
    const raw = readBoard(image, model)
    if (raw?.includes('K') && raw.includes('k')) {
      return { raw, flipped:orient(raw,known), model, marked }
    }
  }

  const scan = await classify(asTiles(image))
  const raw = expand(scan.placement)
  if (scan.minConfidence >= .7 && raw.includes('K') && raw.includes('k')) {
    return { raw, flipped:orient(raw, known), marked }
  }
  // Old custom themes still support the exact FEN and initial calibration.
  try {
    const model = calibrate(image, known)
    model.flipped = false
    const raw = readBoard(image, model)
    if (raw === model.reference || raw === reverse(model.reference)) {
      return { raw, flipped:raw !== model.reference, model, marked }
    }
  } catch { /* No matching known arrangement. */ }
  // For a stylized set require a second, slightly inset crop to agree.
  if (scan.minConfidence >= .4 && scan.meanConfidence > .90) {
    const { width, height, data } = image
    const inset = width/400
    const other = await classify(extractTiles(rgbaToGray(data,width,height),
      {x0:inset, y0:inset, x1:width-inset, y1:height-inset}))
    if (scan.placement === other.placement && other.meanConfidence > .90) {
      return { raw, flipped:orient(raw, known), marked, uncertain:true }
    }
  }
  throw Error('Фигуры неясны. Выдели доску без рамки.')
}

export async function readNext(image, model, classify) {
  if (model) return readBoard(image, model)
  const scan = await classify(asTiles(image))
  const raw = expand(scan.placement)
  return scan.minConfidence >= .4 && scan.meanConfidence > .90 && raw.includes('K') && raw.includes('k') ? raw : null
}
